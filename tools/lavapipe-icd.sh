# Find the lavapipe Vulkan driver manifest (ICD file). Source this file; do not run it.
#
#   . tools/lavapipe-icd.sh
#   icd="$(lavapipe_icd)" || echo "lavapipe is not installed"
#
# Distributions use different file names:
#   Debian, Ubuntu:  lvp_icd.json
#   Fedora, Bazzite: lvp_icd.<arch>.json (for example lvp_icd.x86_64.json)
# lavapipe_icd prints the first file that exists and returns 0, or prints nothing and returns 1.
# Order: lvp_icd.json, then lvp_icd.$(uname -m).json, then any lvp_icd*.json, in each directory of
# TERRANE_ICD_DIRS (space-separated; default "/usr/share/vulkan/icd.d /etc/vulkan/icd.d").
# lavapipe_icd_or_default prints the Debian path when it finds no file, so that a missing lavapipe
# gives "no adapter" and not a silent fall back to a real GPU.

LAVAPIPE_ICD_DEFAULT=/usr/share/vulkan/icd.d/lvp_icd.json

lavapipe_icd() {
    local dir name f
    for dir in ${TERRANE_ICD_DIRS:-/usr/share/vulkan/icd.d /etc/vulkan/icd.d}; do
        for name in lvp_icd.json "lvp_icd.$(uname -m).json"; do
            if [ -f "$dir/$name" ]; then
                printf '%s\n' "$dir/$name"
                return 0
            fi
        done
    done
    for dir in ${TERRANE_ICD_DIRS:-/usr/share/vulkan/icd.d /etc/vulkan/icd.d}; do
        for f in "$dir"/lvp_icd*.json; do
            if [ -f "$f" ]; then
                printf '%s\n' "$f"
                return 0
            fi
        done
    done
    return 1
}

lavapipe_icd_or_default() {
    lavapipe_icd || printf '%s\n' "$LAVAPIPE_ICD_DEFAULT"
}
