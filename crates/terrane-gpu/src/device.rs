//! The compute device: its own wgpu device on the chosen adapter, error callbacks, waiting, and
//! the program and pipeline caches (plan 2.10 "Own device").
//!
//! Owner: GP1a. Programs are cached by the blake3 hash of their WGSL (the pieces joined in
//! order); pipelines by that hash, the entry point and the bind layout of the dispatch.

use crate::adapter::{self, AdapterChoice, AdapterEntry, NoAdapter};
use crate::caps;
use crate::error::{ErrorSlot, from_poll, scoped};
use std::any::Any;
use std::collections::HashMap;
use std::fmt;
use std::num::NonZeroU64;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use terrane_core::gpu::types::{GpuCaps, GpuError};
use terrane_core::gpu::wgsl::{BIND_FIRST_BUFFER, BIND_STRIP, BIND_UNIFORMS};

/// Longest wait for one submission on a hardware adapter before [`GpuError::Timeout`].
pub const WAIT_HARDWARE: Duration = Duration::from_secs(10);
/// Longest wait on a software adapter.
pub const WAIT_SOFTWARE: Duration = Duration::from_secs(100);

/// blake3 of WGSL pieces joined in order (each piece length-prefixed, so the split matters).
pub fn wgsl_hash(pieces: &[&str]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(b"terrane.wgsl.v1");
    for p in pieces {
        h.update(&(p.len() as u64).to_le_bytes());
        h.update(p.as_bytes());
    }
    *h.finalize().as_bytes()
}

/// The WGSL pieces joined with newlines, as compiled.
pub fn join_wgsl(pieces: &[&str]) -> String {
    pieces.join("\n")
}

/// Bind layout of a dispatch: binding 0 and 1 uniforms, then `buffers` storage buffers; bit `i`
/// of `writable` makes `binds[i]` read-write.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LayoutKey {
    pub buffers: u8,
    pub writable: u8,
}

impl LayoutKey {
    /// The layout of `writable` flags, one per bound buffer (at most 8).
    pub fn of(writable: &[bool]) -> Option<LayoutKey> {
        if writable.len() > GpuCaps::MAX_KERNEL_BUFFERS as usize {
            return None;
        }
        let mut mask = 0u8;
        for (i, w) in writable.iter().enumerate() {
            if *w {
                mask |= 1 << i;
            }
        }
        Some(LayoutKey {
            buffers: writable.len() as u8,
            writable: mask,
        })
    }

    /// The bind group layout entries of this key.
    pub fn entries(&self) -> Vec<wgpu::BindGroupLayoutEntry> {
        // The strip uniform is always 16 bytes; the kernel's block has any size, checked
        // against the bound buffer when the dispatch is validated.
        let uniform = |binding, min| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: NonZeroU64::new(min),
            },
            count: None,
        };
        let mut v = vec![uniform(BIND_STRIP, 16), uniform(BIND_UNIFORMS, 0)];
        for i in 0..u32::from(self.buffers) {
            v.push(wgpu::BindGroupLayoutEntry {
                binding: BIND_FIRST_BUFFER + i,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage {
                        read_only: self.writable & (1 << i) == 0,
                    },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            });
        }
        v
    }
}

/// Why the device could not be opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenError {
    NoAdapter(NoAdapter),
    RequestDevice(String),
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OpenError::NoAdapter(n) => write!(f, "{n}"),
            OpenError::RequestDevice(s) => write!(f, "device request failed: {s}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct PipeKey {
    program: [u8; 32],
    entry: String,
    layout: LayoutKey,
}

#[derive(Default)]
struct Caches {
    modules: HashMap<[u8; 32], wgpu::ShaderModule>,
    layouts: HashMap<LayoutKey, (wgpu::BindGroupLayout, wgpu::PipelineLayout)>,
    pipelines: HashMap<PipeKey, wgpu::ComputePipeline>,
    /// The unmapped staging buffers of the readback ([`crate::readback::read_into`]).
    staging: Vec<wgpu::Buffer>,
}

/// Why a [`poll`] did not finish.
#[derive(Debug)]
pub enum PollFailed {
    /// wgpu gave an error (a timeout).
    Error(wgpu::PollError),
    /// wgpu panicked, as it does when the driver answers "device lost": the device is of no more
    /// use. The text is that of the panic.
    Panicked(String),
}

impl fmt::Display for PollFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PollFailed::Error(e) => write!(f, "{e}"),
            PollFailed::Panicked(s) => write!(f, "device lost: {s}"),
        }
    }
}

/// `device.poll`, where a panic of wgpu is an error: for a real loss wgpu panics and does not
/// return one. Its locks do not poison, so the device can still be dropped after it.
pub fn poll(
    device: &wgpu::Device,
    poll_type: wgpu::PollType,
) -> Result<wgpu::PollStatus, PollFailed> {
    catch_poll(|| device.poll(poll_type))
}

fn catch_poll(
    poll: impl FnOnce() -> Result<wgpu::PollStatus, wgpu::PollError>,
) -> Result<wgpu::PollStatus, PollFailed> {
    match catch_unwind(AssertUnwindSafe(poll)) {
        Ok(r) => r.map_err(PollFailed::Error),
        Err(payload) => Err(PollFailed::Panicked(panic_text(payload.as_ref()))),
    }
}

/// The text of a caught panic.
pub(crate) fn panic_text(payload: &(dyn Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".into())
}

/// The compute device and its caches.
pub struct GpuDevice {
    adapter: wgpu::Adapter,
    entry: AdapterEntry,
    adapters: Vec<AdapterEntry>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    caps: GpuCaps,
    heap: crate::heap::HeapQuery,
    errors: ErrorSlot,
    caches: Mutex<Caches>,
    /// Injected fault: every poll panics from now on, as wgpu does after a real loss.
    poll_panics: AtomicBool,
    /// Injected fault: the drop waits this long and then panics, as wgpu can do on a dead card
    /// with work in the queue. Zero = no fault.
    drop_fault: Mutex<Duration>,
}

impl Drop for GpuDevice {
    fn drop(&mut self) {
        let wait = *self.drop_fault.lock().unwrap_or_else(|p| p.into_inner());
        if !wait.is_zero() {
            std::thread::sleep(wait);
            panic!("Unexpected error while waiting for queue idle on drop (injected)");
        }
    }
}

impl fmt::Debug for GpuDevice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GpuDevice")
            .field("adapter", &self.entry)
            .finish()
    }
}

impl GpuDevice {
    /// Choose an adapter by `choice` and open a compute device on it with the adapter's own
    /// limits. Never panics; errors of the device are captured from here on.
    pub fn open(choice: &AdapterChoice) -> Result<GpuDevice, OpenError> {
        let instance = adapter::instance();
        let list = adapter::enumerate(&instance);
        let entries: Vec<AdapterEntry> = list.iter().map(|(_, e)| e.clone()).collect();
        let i = adapter::pick(&entries, choice).map_err(OpenError::NoAdapter)?;
        let Some((adapter, entry)) = list.into_iter().nth(i) else {
            return Err(OpenError::NoAdapter(NoAdapter::NoVulkan));
        };
        let mut caps = caps::caps_of(&adapter, choice.allow_software);
        // GP1b: the device-local heap sizes through the raw Vulkan handle.
        let heap = crate::heap::query(&adapter);
        crate::heap::fill_caps(&mut caps, &heap);
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("terrane-compute"),
            required_features: caps::required_features(adapter.features()),
            required_limits: caps::required_limits(&adapter.limits()),
            ..Default::default()
        }))
        .map_err(|e| OpenError::RequestDevice(e.to_string()))?;
        let errors = ErrorSlot::default();
        let sink = errors.clone();
        device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| {
            sink.record(crate::error::from_wgpu(&e));
        }));
        let lost = errors.clone();
        device.set_device_lost_callback(move |reason, msg| {
            lost.set_lost(format!("{reason:?}: {msg}"));
        });
        Ok(GpuDevice {
            adapter,
            entry,
            adapters: entries,
            device,
            queue,
            caps,
            heap,
            errors,
            caches: Mutex::new(Caches::default()),
            poll_panics: AtomicBool::new(false),
            drop_fault: Mutex::new(Duration::ZERO),
        })
    }

    pub fn caps(&self) -> &GpuCaps {
        &self.caps
    }

    /// The device-local heap query (GP1b; its largest heap is `caps().device_local_heap_bytes`).
    pub fn heap(&self) -> &crate::heap::HeapQuery {
        &self.heap
    }

    /// The chosen adapter.
    pub fn adapter_entry(&self) -> &AdapterEntry {
        &self.entry
    }

    /// Every Vulkan adapter seen when the device was opened.
    pub fn adapters(&self) -> &[AdapterEntry] {
        &self.adapters
    }

    /// The wgpu adapter (GP1b reads the heaps through it).
    pub fn wgpu_adapter(&self) -> &wgpu::Adapter {
        &self.adapter
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    /// Uncaptured errors and the lost state.
    pub fn errors(&self) -> &ErrorSlot {
        &self.errors
    }

    /// True once the device-lost callback has run.
    pub fn is_lost(&self) -> bool {
        self.errors.lost().is_some()
    }

    /// Every wait on this device panics from now on (the injected fault `PanicInPoll`).
    pub(crate) fn panic_in_poll(&self) {
        self.poll_panics.store(true, Ordering::Relaxed);
    }

    /// The drop of this device waits `wait` and then panics (fault injection for tests).
    pub fn panic_in_drop(&self, wait: Duration) {
        *self.drop_fault.lock().unwrap_or_else(|p| p.into_inner()) = wait;
    }

    /// The staging buffers of the readback, for one read ([`GpuDevice::put_staging`]).
    pub(crate) fn take_staging(&self) -> Vec<wgpu::Buffer> {
        let mut c = self.caches.lock().unwrap_or_else(|p| p.into_inner());
        std::mem::take(&mut c.staging)
    }

    pub(crate) fn put_staging(&self, free: Vec<wgpu::Buffer>) {
        let mut c = self.caches.lock().unwrap_or_else(|p| p.into_inner());
        c.staging = free;
    }

    /// Longest wait for one submission on this adapter.
    pub fn wait_limit(&self) -> Duration {
        if self.caps.is_software() {
            WAIT_SOFTWARE
        } else {
            WAIT_HARDWARE
        }
    }

    /// Wait for `index` (or the last submission) to finish, then report a lost device or an
    /// uncaptured error.
    pub fn wait(&self, index: Option<wgpu::SubmissionIndex>) -> Result<(), GpuError> {
        self.wait_at_most(index, self.wait_limit())
    }

    /// [`GpuDevice::wait`] with its own timeout (GP1b: the watchdog's time left).
    pub fn wait_at_most(
        &self,
        index: Option<wgpu::SubmissionIndex>,
        timeout: Duration,
    ) -> Result<(), GpuError> {
        let r = catch_poll(|| {
            if self.poll_panics.load(Ordering::Relaxed) {
                panic!("Error in Device::poll: Parent device is lost (injected)");
            }
            self.device.poll(wgpu::PollType::Wait {
                submission_index: index,
                timeout: Some(timeout),
            })
        });
        if let Err(PollFailed::Panicked(message)) = &r
            && !self.is_lost()
        {
            self.errors.set_lost(message.clone());
        }
        if self.is_lost() {
            return Err(GpuError::DeviceLost);
        }
        r.map_err(|e| match e {
            PollFailed::Error(e) => from_poll(&e),
            PollFailed::Panicked(_) => GpuError::DeviceLost,
        })?;
        match self.errors.take() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn caches(&self) -> MutexGuard<'_, Caches> {
        self.caches.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The shader module of WGSL pieces (cached by [`wgsl_hash`]); a compile error is
    /// [`GpuError::Validation`] and is not cached.
    pub fn module(&self, pieces: &[&str]) -> Result<([u8; 32], wgpu::ShaderModule), GpuError> {
        let hash = wgsl_hash(pieces);
        if let Some(m) = self.caches().modules.get(&hash) {
            return Ok((hash, m.clone()));
        }
        let src = join_wgsl(pieces);
        let m = scoped(&self.device, || {
            Ok(self
                .device
                .create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: None,
                    source: wgpu::ShaderSource::Wgsl(src.into()),
                }))
        })?;
        self.caches().modules.insert(hash, m.clone());
        Ok((hash, m))
    }

    fn layout(
        &self,
        key: LayoutKey,
    ) -> Result<(wgpu::BindGroupLayout, wgpu::PipelineLayout), GpuError> {
        if let Some(l) = self.caches().layouts.get(&key) {
            return Ok(l.clone());
        }
        let l = scoped(&self.device, || {
            let bgl = self
                .device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: None,
                    entries: &key.entries(),
                });
            let pl = self
                .device
                .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: None,
                    bind_group_layouts: &[Some(&bgl)],
                    immediate_size: 0,
                });
            Ok((bgl, pl))
        })?;
        self.caches().layouts.insert(key, l.clone());
        Ok(l)
    }

    /// The pipeline of a cached program, entry point and bind layout (cached), with its bind
    /// group layout. A mismatch between shader and layout is [`GpuError::Validation`].
    pub fn pipeline(
        &self,
        program: [u8; 32],
        module: &wgpu::ShaderModule,
        entry: &str,
        layout: LayoutKey,
    ) -> Result<(wgpu::ComputePipeline, wgpu::BindGroupLayout), GpuError> {
        let (bgl, pl) = self.layout(layout)?;
        let key = PipeKey {
            program,
            entry: entry.to_string(),
            layout,
        };
        if let Some(p) = self.caches().pipelines.get(&key) {
            return Ok((p.clone(), bgl));
        }
        let p = scoped(&self.device, || {
            Ok(self
                .device
                .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: None,
                    layout: Some(&pl),
                    module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    cache: None,
                }))
        })?;
        self.caches().pipelines.insert(key, p.clone());
        Ok((p, bgl))
    }

    /// Cached programs (shader modules).
    pub fn cached_programs(&self) -> usize {
        self.caches().modules.len()
    }

    /// Cached pipelines.
    pub fn cached_pipelines(&self) -> usize {
        self.caches().pipelines.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wgsl_hash_depends_on_text_and_split() {
        let a = wgsl_hash(&["ab", "c"]);
        assert_eq!(a, wgsl_hash(&["ab", "c"]));
        assert_ne!(a, wgsl_hash(&["a", "bc"]));
        assert_ne!(a, wgsl_hash(&["ab", "d"]));
        assert_ne!(wgsl_hash(&[]), wgsl_hash(&[""]));
        assert_eq!(join_wgsl(&["a", "b"]), "a\nb");
    }

    #[test]
    fn layout_key_and_entries() {
        assert_eq!(
            LayoutKey::of(&[true, false, true]),
            Some(LayoutKey {
                buffers: 3,
                writable: 0b101
            })
        );
        assert_eq!(LayoutKey::of(&[false; 9]), None);
        let k = LayoutKey::of(&[false, true]).unwrap();
        let e = k.entries();
        assert_eq!(e.len(), 4);
        assert_eq!(e[0].binding, BIND_STRIP);
        assert_eq!(e[1].binding, BIND_UNIFORMS);
        assert_eq!(e[2].binding, BIND_FIRST_BUFFER);
        let ro = |x: &wgpu::BindGroupLayoutEntry| match x.ty {
            wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                ..
            } => Some(read_only),
            _ => None,
        };
        assert_eq!(ro(&e[2]), Some(true));
        assert_eq!(ro(&e[3]), Some(false));
        assert_eq!(ro(&e[0]), None);
    }

    #[test]
    fn open_error_text() {
        assert_eq!(
            OpenError::NoAdapter(NoAdapter::NoVulkan).to_string(),
            "no Vulkan adapter"
        );
        assert!(
            OpenError::RequestDevice("x".into())
                .to_string()
                .contains("x")
        );
    }
}
