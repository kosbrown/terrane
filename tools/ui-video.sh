#!/usr/bin/env bash
# Record a UI script as a video (A2; plan 4 "Automation", plan 1 delivery: the demo video is
# recorded from the real app).
#
#   tools/ui-video.sh SCRIPT.jsonl OUT.(mp4|webm) [--fps N] [--window] [--size WxH] [--keep DIR] [--release]
#
# Runs the script with a virtual clock of 1/fps s per frame and --record-frames into a folder,
# then encodes the PNG frames with ffmpeg (H.264 for .mp4, VP9 for .webm). By default the app
# runs offscreen (kittest host, lavapipe, no X server); --window records the real window under
# xvfb-run. --keep keeps the frames in DIR. Exit code: the script's (0 passed), 2 on bad usage,
# 3 when encoding fails.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
usage() { sed -n '2,11p' "$0"; }
[ $# -ge 2 ] || { usage >&2; exit 2; }
script="$1"; video="$2"; shift 2
fps=30; window=0; size=1600x1000; keep=""; profile=dev
while [ $# -gt 0 ]; do
    case "$1" in
        --fps) fps="$2"; shift 2 ;;
        --window) window=1; shift ;;
        --size) size="$2"; shift 2 ;;
        --keep) keep="$2"; shift 2 ;;
        --release) profile=release; shift ;;
        -h|--help) usage; exit 0 ;;
        *) echo "ui-video: unknown argument $1" >&2; exit 2 ;;
    esac
done
[ -f "$script" ] || { echo "ui-video: no script $script" >&2; exit 2; }
case "$fps" in ''|*[!0-9]*) echo "ui-video: --fps must be a whole number" >&2; exit 2 ;; esac
[ "$fps" -ge 1 ] && [ "$fps" -le 120 ] || { echo "ui-video: --fps 1 ... 120" >&2; exit 2; }
command -v ffmpeg >/dev/null || { echo "ui-video: ffmpeg is not installed" >&2; exit 3; }

work="${keep:-$(mktemp -d -t terrane-ui-video.XXXXXX)}"
mkdir -p "$work"
rm -rf "$work/frames"
dt="$(python3 -c "print(1/$fps)")"

cargo_flags=(-p terrane-app --features trial-nodes)
[ "$profile" = release ] && cargo_flags+=(--release)
"$root/tools/agent-env.sh" "${TERRANE_PACKAGE:-A2}" app -- cargo build "${cargo_flags[@]}" >&2
bin="$root/target-app/$( [ "$profile" = release ] && echo release || echo debug )/terrane-app"
. "$root/tools/lavapipe-icd.sh"
export VK_ICD_FILENAMES="${VK_ICD_FILENAMES:-$(lavapipe_icd_or_default)}"
export LP_NUM_THREADS="${LP_NUM_THREADS:-2}"
export TERRANE_SCRIPT_OUT="${TERRANE_SCRIPT_OUT:-$work/script}"

args=(--script "$script" --exit-after-script --fixed-dt "$dt" --record-frames "$work/frames" --window-size "$size")
set +e
if [ "$window" = 1 ]; then
    w="${size%x*}"; h="${size#*x}"
    xvfb-run -a -s "-screen 0 $((w + 64))x$((h + 64))x24" "$bin" "${args[@]}"
else
    "$bin" --offscreen "${args[@]}"
fi
code=$?
set -e
[ -f "$work/frames/frame_000001.png" ] || { echo "ui-video: no frames recorded" >&2; exit 3; }

case "$video" in
    *.webm) codec=(-c:v libvpx-vp9 -b:v 0 -crf 32 -row-mt 1) ;;
    *) codec=(-c:v libx264 -preset veryfast -crf 20 -pix_fmt yuv420p -movflags +faststart) ;;
esac
ffmpeg -hide_banner -loglevel error -y -framerate "$fps" -i "$work/frames/frame_%06d.png" \
    -vf "pad=ceil(iw/2)*2:ceil(ih/2)*2" "${codec[@]}" "$video" || { echo "ui-video: ffmpeg failed" >&2; exit 3; }
n="$(ls "$work/frames" | grep -c '^frame_')"
echo "ui-video: $n frames at $fps fps -> $video (script exit $code)"
[ -n "$keep" ] || rm -rf "$work"
exit "$code"
