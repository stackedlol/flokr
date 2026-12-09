# Sourced by the tapes: step into the world scripts/demo/setup.sh built.
demo=${FLOKR_DEMO:-/tmp/flokr-demo}
repo=$(cd "$(dirname "${BASH_SOURCE:-$0}")/../.." 2>/dev/null && pwd || pwd)
export FLOKR_DEMO="$demo"
export HOME="$demo/home"
export TMUX_TMPDIR="$demo/tmux"
export PATH="$repo/target/release:$PATH"
export SHELL=/bin/zsh
unset TMUX TMUX_PANE XDG_CONFIG_HOME
PROMPT='%F{8}%1~%f %F{5}❯%f '
cd "$HOME/code/api"
