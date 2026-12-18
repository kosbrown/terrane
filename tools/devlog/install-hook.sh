#!/bin/sh
# Installs the git post-commit hook that regenerates devlog.md after every commit.
# The hook never fails a commit: errors go to .git/devlog-hook.log.
set -e
root=$(git rev-parse --show-toplevel)
hook="$(git rev-parse --git-path hooks)/post-commit"
cat > "$hook" <<'H'
#!/bin/sh
root=$(git rev-parse --show-toplevel)
python3 "$root/tools/devlog/devlog.py" >/dev/null 2>>"$(git rev-parse --git-dir)/devlog-hook.log" || true
H
chmod +x "$hook"
echo "installed $hook"
