#!/bin/sh
# Build the throwaway world the README's GIFs are recorded in.
#
# It has its own HOME and its own tmux server, so nothing here touches your
# real flokr, your config or your sessions: three projects with icons, a
# config whose agents are scripts/demo/agent (a stand-in that calls no model),
# and a made-up week of Claude Code usage so the greeting has a chart to draw.
#
#   cargo build --release
#   scripts/demo/setup.sh && vhs scripts/demo/hero.tape
#   scripts/demo/setup.sh && vhs scripts/demo/swarm.tape
#
# Set FLOKR_DEMO to build it somewhere other than /tmp/flokr-demo.
set -eu

repo=$(cd "$(dirname "$0")/../.." && pwd)
demo=${FLOKR_DEMO:-/tmp/flokr-demo}

# A server left over from the last take would hand the next one its spaces.
if [ -d "$demo/tmux" ]; then
  TMUX_TMPDIR="$demo/tmux" tmux -L flokr kill-server 2>/dev/null || true
fi
rm -rf "$demo"
mkdir -p "$demo/home/.config/flokr" "$demo/tmux"
home="$demo/home"

# Projects, each with an icon for its space row to wear.
icon() {
  mkdir -p "$home/code/$1"
  printf '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16">%s</svg>\n' "$2" > "$home/code/$1/favicon.svg"
}
icon api   '<path d="M8 1l6 3.5v7L8 15l-6-3.5v-7z" fill="#000"/>'
icon web   '<circle cx="8" cy="8" r="7" fill="none" stroke="#000" stroke-width="3"/>'
icon infra '<path d="M8 1l7 13H1z" fill="#000"/>'
for p in docs billing mobile; do mkdir -p "$home/code/$p"; done

# A prompt with no user or host in it, for every shell the demo opens.
cat > "$home/.zshrc" <<'EOF'
PROMPT='%F{8}%1~%f %F{5}❯%f '
EOF
cp "$home/.zshrc" "$home/.bashrc"

# A silent chime: the ready trail stays on, and nothing plays mid-take.
if command -v ffmpeg >/dev/null 2>&1; then
  ffmpeg -loglevel error -f lavfi -i anullsrc=r=8000:cl=mono -t 0.1 "$demo/silence.wav"
fi

cat > "$home/.config/flokr/config.toml" <<EOF
default_agent = "claude"
notify = false
sound = true
sound_path = "$demo/silence.wav"

[agents.claude]
cmd = "$repo/scripts/demo/agent"

[agents.codex]
cmd = "$repo/scripts/demo/agent"

[[spaces]]
name = "api"
path = "$home/code/api"

[[spaces]]
name = "web"
path = "$home/code/web"

[[spaces]]
name = "infra"
path = "$home/code/infra"
EOF

# A week of made-up session logs, in the shape flokr's greeting reads.
python3 - "$home" <<'EOF'
import json, os, random, sys, time
home = sys.argv[1]
# Compact, as Claude Code writes them: flokr matches `"type":"assistant"` as text.
line = lambda o: json.dumps(o, separators=(",", ":")) + "\n"
random.seed(7)
now = int(time.time())
# Newest last, so the greeting's cards come out docs, billing, mobile.
projects = ["mobile", "billing", "infra", "web", "api", "docs"]
for rank, name in enumerate(projects):
    cwd = f"{home}/code/{name}"
    d = f"{home}/.claude/projects/-demo-{name}"
    os.makedirs(d, exist_ok=True)
    path = f"{d}/session.jsonl"
    with open(path, "w") as f:
        f.write(line({"type": "summary", "cwd": cwd}))
        for hour in range(7 * 24, 0, -1):
            t = now - hour * 3600
            local = time.localtime(t)
            busy = local.tm_wday < 5 and 9 <= local.tm_hour <= 19
            if not busy and random.random() > 0.08:
                continue
            weight = 1.0 if busy else 0.3
            for i in range(random.randint(0, int(5 * weight)) if rank % 2 else random.randint(1, int(8 * weight) + 1)):
                s = t + random.randint(0, 3599)
                stamp = time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime(s))
                f.write(line({"type": "user", "timestamp": stamp, "cwd": cwd,
                                    "origin": {"kind": "human"}, "message": {"content": "…"}}))
                for j in range(random.randint(2, 6)):
                    f.write(line({"type": "assistant", "timestamp": stamp, "requestId": f"{name}-{hour}-{i}-{j}",
                                        "message": {"usage": {"input_tokens": random.randint(200, 3000),
                                                              "output_tokens": random.randint(300, 4000),
                                                              "cache_read_input_tokens": random.randint(20000, 90000)}}}))
    stamp = now - (len(projects) - rank) * 600
    os.utime(path, (stamp, stamp))
EOF

echo "demo world in $demo; record with: vhs scripts/demo/hero.tape"
