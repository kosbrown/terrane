//! Point writers (plan 5: "Point cloud CSV, binary PLY; fragments, plants, habitats; streamed;
//! x, y, z, scale, yaw, class, r, g, b").
//!
//! Owner: E5.
//!
//! Both writers stream: points go out one at a time through a fixed-size buffer, so memory does
//! not grow with the number of points. The PLY writer writes a fixed-width vertex count in the
//! header and patches it in [`PlyPointWriter::finish`] (the sink must be seekable), so the count
//! need not be known in advance. Number text is Rust's shortest round-trip form: the same points
//! give the same bytes on every machine.

use crate::io::common::{IoError, IoResult};
use crate::points::{Point, PointSet};
use std::io::{Seek, SeekFrom, Write};

/// The CSV header line (without the newline).
pub const CSV_HEADER: &str = "x,y,z,scale,yaw,class,r,g,b";

/// Writes points as CSV text with the header [`CSV_HEADER`].
pub struct CsvPointWriter<W: Write> {
    w: W,
    count: u64,
    line: String,
}

impl<W: Write> CsvPointWriter<W> {
    /// Writes the header.
    pub fn new(mut w: W) -> IoResult<Self> {
        writeln!(w, "{CSV_HEADER}")?;
        Ok(Self {
            w,
            count: 0,
            line: String::with_capacity(128),
        })
    }

    /// Writes one point.
    pub fn push(&mut self, p: &Point) -> IoResult<()> {
        use std::fmt::Write as _;
        self.line.clear();
        let [r, g, b, _] = p.color;
        let _ = writeln!(
            self.line,
            "{},{},{},{},{},{},{},{},{}",
            p.pos[0], p.pos[1], p.z, p.scale, p.yaw, p.class, r, g, b
        );
        self.w.write_all(self.line.as_bytes())?;
        self.count += 1;
        Ok(())
    }

    /// Writes every point of a set.
    pub fn push_set(&mut self, s: &PointSet) -> IoResult<()> {
        check_set(s)?;
        for i in 0..s.len() {
            if let Some(p) = s.get(i) {
                self.push(&p)?;
            }
        }
        Ok(())
    }

    /// Points written so far.
    pub fn count(&self) -> u64 {
        self.count
    }

    /// Flushes and returns the sink and the number of points.
    pub fn finish(mut self) -> IoResult<(W, u64)> {
        self.w.flush()?;
        Ok((self.w, self.count))
    }
}

fn check_set(s: &PointSet) -> IoResult<()> {
    if !s.is_consistent() {
        return Err(IoError::Invalid(
            "point set columns have different lengths".into(),
        ));
    }
    Ok(())
}

/// Width of the patched vertex count in the PLY header.
const COUNT_DIGITS: usize = 20;
/// Bytes of one PLY point record.
pub const PLY_POINT_BYTES: usize = 8 + 8 + 4 + 4 + 4 + 2 + 3;

/// Writes points as binary little-endian PLY: `double x, double y, float z, float scale,
/// float yaw, ushort class, uchar red, green, blue`.
pub struct PlyPointWriter<W: Write + Seek> {
    w: W,
    count: u64,
    count_at: u64,
}

impl<W: Write + Seek> PlyPointWriter<W> {
    /// Writes the header with a placeholder count.
    pub fn new(mut w: W) -> IoResult<Self> {
        let start = w.stream_position()?;
        let pre = "ply\nformat binary_little_endian 1.0\ncomment Terrane points, z up, yaw in radians\nelement vertex ";
        w.write_all(pre.as_bytes())?;
        let count_at = start + pre.len() as u64;
        w.write_all(format!("{:0width$}\n", 0, width = COUNT_DIGITS).as_bytes())?;
        w.write_all(
            b"property double x\nproperty double y\nproperty float z\nproperty float scale\nproperty float yaw\nproperty ushort class\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nend_header\n",
        )?;
        Ok(Self {
            w,
            count: 0,
            count_at,
        })
    }

    /// Writes one point.
    pub fn push(&mut self, p: &Point) -> IoResult<()> {
        let mut b = [0u8; PLY_POINT_BYTES];
        b[0..8].copy_from_slice(&p.pos[0].to_le_bytes());
        b[8..16].copy_from_slice(&p.pos[1].to_le_bytes());
        b[16..20].copy_from_slice(&p.z.to_le_bytes());
        b[20..24].copy_from_slice(&p.scale.to_le_bytes());
        b[24..28].copy_from_slice(&p.yaw.to_le_bytes());
        b[28..30].copy_from_slice(&p.class.to_le_bytes());
        b[30..33].copy_from_slice(&p.color[..3]);
        self.w.write_all(&b)?;
        self.count += 1;
        Ok(())
    }

    /// Writes every point of a set.
    pub fn push_set(&mut self, s: &PointSet) -> IoResult<()> {
        check_set(s)?;
        for i in 0..s.len() {
            if let Some(p) = s.get(i) {
                self.push(&p)?;
            }
        }
        Ok(())
    }

    /// Points written so far.
    pub fn count(&self) -> u64 {
        self.count
    }

    /// Patches the vertex count, flushes, and returns the sink and the number of points.
    pub fn finish(mut self) -> IoResult<(W, u64)> {
        let end = self.w.stream_position()?;
        self.w.seek(SeekFrom::Start(self.count_at))?;
        self.w
            .write_all(format!("{:0width$}", self.count, width = COUNT_DIGITS).as_bytes())?;
        self.w.seek(SeekFrom::Start(end))?;
        self.w.flush()?;
        Ok((self.w, self.count))
    }
}

/// Writes a point set as a CSV file.
pub fn write_points_csv(path: &std::path::Path, s: &PointSet) -> IoResult<u64> {
    let mut n = 0;
    crate::io::common::write_file_with(path, |w| {
        let mut cw = CsvPointWriter::new(w)?;
        cw.push_set(s)?;
        n = cw.finish()?.1;
        Ok(())
    })?;
    Ok(n)
}

/// Writes a point set as a binary PLY file.
pub fn write_points_ply(path: &std::path::Path, s: &PointSet) -> IoResult<u64> {
    let mut n = 0;
    crate::io::common::write_file_with(path, |w| {
        let mut pw = PlyPointWriter::new(w)?;
        pw.push_set(s)?;
        n = pw.finish()?.1;
        Ok(())
    })?;
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn pt(i: u64) -> Point {
        let h = |s: u32| crate::ops::hash::hash(i, s, i as i64, 0, 0);
        Point {
            pos: [
                crate::ops::hash::to_unit(h(1)) as f64 * 262_144.0 + 0.125,
                -(crate::ops::hash::to_unit(h(2)) as f64) * 1000.0,
            ],
            z: crate::ops::hash::to_signed(h(3)) * 4000.0,
            scale: crate::ops::hash::to_unit(h(4)) + 0.5,
            yaw: crate::ops::hash::to_signed(h(5)) * 3.0,
            class: h(6) as u16,
            color: (h(7)).to_le_bytes(),
        }
    }

    fn parse_ply_points(b: &[u8]) -> Vec<Point> {
        let end = b.windows(11).position(|w| w == b"end_header\n").unwrap() + 11;
        let head = std::str::from_utf8(&b[..end]).unwrap();
        let n: usize = head
            .lines()
            .find(|l| l.starts_with("element vertex "))
            .unwrap()
            .rsplit(' ')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(b.len(), end + n * PLY_POINT_BYTES);
        (0..n)
            .map(|i| {
                let r = &b[end + i * PLY_POINT_BYTES..end + (i + 1) * PLY_POINT_BYTES];
                Point {
                    pos: [
                        f64::from_le_bytes(r[0..8].try_into().unwrap()),
                        f64::from_le_bytes(r[8..16].try_into().unwrap()),
                    ],
                    z: f32::from_le_bytes(r[16..20].try_into().unwrap()),
                    scale: f32::from_le_bytes(r[20..24].try_into().unwrap()),
                    yaw: f32::from_le_bytes(r[24..28].try_into().unwrap()),
                    class: u16::from_le_bytes(r[28..30].try_into().unwrap()),
                    color: [r[30], r[31], r[32], 0],
                }
            })
            .collect()
    }

    #[test]
    fn csv_and_ply_round_trip() {
        let mut set = PointSet::default();
        for i in 0..100 {
            set.push(pt(i));
        }
        let mut cw = CsvPointWriter::new(Vec::new()).unwrap();
        cw.push_set(&set).unwrap();
        let (bytes, n) = cw.finish().unwrap();
        assert_eq!(n, 100);
        let text = String::from_utf8(bytes).unwrap();
        let mut lines = text.lines();
        assert_eq!(lines.next(), Some(CSV_HEADER));
        for (i, l) in lines.enumerate() {
            let p = pt(i as u64);
            let f: Vec<&str> = l.split(',').collect();
            assert_eq!(f.len(), 9);
            assert_eq!(f[0].parse::<f64>().unwrap(), p.pos[0]);
            assert_eq!(f[1].parse::<f64>().unwrap(), p.pos[1]);
            assert_eq!(f[2].parse::<f32>().unwrap(), p.z);
            assert_eq!(f[4].parse::<f32>().unwrap(), p.yaw);
            assert_eq!(f[5].parse::<u16>().unwrap(), p.class);
            assert_eq!(f[8].parse::<u8>().unwrap(), p.color[2]);
        }
        let mut pw = PlyPointWriter::new(Cursor::new(Vec::new())).unwrap();
        pw.push_set(&set).unwrap();
        assert_eq!(pw.count(), 100);
        let (c, n) = pw.finish().unwrap();
        assert_eq!(n, 100);
        let back = parse_ply_points(c.get_ref());
        for (i, p) in back.iter().enumerate() {
            let mut want = pt(i as u64);
            want.color[3] = 0;
            assert_eq!(*p, want);
        }
        // Empty and inconsistent sets.
        let (c, n) = PlyPointWriter::new(Cursor::new(Vec::new()))
            .unwrap()
            .finish()
            .unwrap();
        assert_eq!(n, 0);
        assert!(parse_ply_points(c.get_ref()).is_empty());
        let mut bad = set.clone();
        bad.z.pop();
        assert!(
            CsvPointWriter::new(Vec::new())
                .unwrap()
                .push_set(&bad)
                .is_err()
        );
        assert!(
            PlyPointWriter::new(Cursor::new(Vec::new()))
                .unwrap()
                .push_set(&bad)
                .is_err()
        );
    }

    #[test]
    fn file_helpers() {
        let dir = tempfile::tempdir().unwrap();
        let mut set = PointSet::default();
        set.push(pt(1));
        set.push(pt(2));
        assert_eq!(
            write_points_csv(&dir.path().join("p.csv"), &set).unwrap(),
            2
        );
        assert_eq!(
            write_points_ply(&dir.path().join("p.ply"), &set).unwrap(),
            2
        );
        let b = std::fs::read(dir.path().join("p.ply")).unwrap();
        assert_eq!(parse_ply_points(&b).len(), 2);
        let t = std::fs::read_to_string(dir.path().join("p.csv")).unwrap();
        assert_eq!(t.lines().count(), 3);
    }

    /// A seekable sink that keeps only the header and counts the rest (no memory growth).
    struct CountingSink {
        head: Vec<u8>,
        pos: u64,
        len: u64,
    }

    impl Write for CountingSink {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            for (k, &b) in buf.iter().enumerate() {
                let at = self.pos as usize + k;
                if at < 4096 {
                    if at >= self.head.len() {
                        self.head.resize(at + 1, 0);
                    }
                    self.head[at] = b;
                } else {
                    break;
                }
            }
            self.pos += buf.len() as u64;
            self.len = self.len.max(self.pos);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Seek for CountingSink {
        fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
            if let SeekFrom::Start(p) = to {
                self.pos = p;
            }
            Ok(self.pos)
        }
    }

    fn vm_hwm_kib() -> Option<u64> {
        let s = std::fs::read_to_string("/proc/self/status").ok()?;
        s.lines()
            .find(|l| l.starts_with("VmHWM:"))?
            .split_whitespace()
            .nth(1)?
            .parse()
            .ok()
    }

    const CHILD_ENV: &str = "TERRANE_E5_STREAM_CHILD";

    /// The body run in a child process (a clean peak-memory counter).
    fn stream_ten_million() {
        const N: u64 = 10_000_000;
        let before = vm_hwm_kib().unwrap_or(0);
        let mut pw = PlyPointWriter::new(std::io::BufWriter::with_capacity(
            1 << 16,
            CountingSink {
                head: Vec::new(),
                pos: 0,
                len: 0,
            },
        ))
        .unwrap();
        let mut cw =
            CsvPointWriter::new(std::io::BufWriter::with_capacity(1 << 16, std::io::sink()))
                .unwrap();
        for i in 0..N {
            let p = Point {
                pos: [i as f64 * 0.5, (i % 4096) as f64],
                z: (i % 1000) as f32,
                scale: 1.0,
                yaw: 0.25,
                class: (i % 7) as u16,
                color: [1, 2, 3, 255],
            };
            pw.push(&p).unwrap();
            cw.push(&p).unwrap();
        }
        let (sink, n) = pw.finish().unwrap();
        let sink = sink.into_inner().map_err(|e| e.into_error()).unwrap();
        assert_eq!(n, N);
        assert_eq!(cw.finish().unwrap().1, N);
        let head = String::from_utf8_lossy(&sink.head[..200]).to_string();
        assert!(
            head.contains("element vertex 00000000000010000000\n"),
            "{head}"
        );
        let end = sink
            .head
            .windows(11)
            .position(|w| w == b"end_header\n")
            .unwrap()
            + 11;
        assert_eq!(sink.len, end as u64 + N * PLY_POINT_BYTES as u64);
        let after = vm_hwm_kib().unwrap_or(0);
        // 10 M points held in memory would need more than 300 MB; the stream stays far below.
        let grown = after.saturating_sub(before);
        println!("peak memory grew by {grown} KiB for {N} points");
        assert!(grown < 32 * 1024, "peak memory grew by {grown} KiB");
    }

    #[test]
    fn ten_million_points_stream_with_bounded_memory() {
        if std::env::var_os(CHILD_ENV).is_some() {
            stream_ten_million();
            return;
        }
        // Re-run this test alone in a child process, so other tests cannot raise the peak.
        let exe = std::env::current_exe().unwrap();
        let out = std::process::Command::new(exe)
            .args([
                "--exact",
                "io::points_out::tests::ten_million_points_stream_with_bounded_memory",
                "--test-threads=1",
                "--nocapture",
            ])
            .env(CHILD_ENV, "1")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).to_string()
            + &String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{text}");
        assert!(text.contains("1 passed"), "{text}");
        assert!(text.contains("peak memory grew by"), "{text}");
    }
}
