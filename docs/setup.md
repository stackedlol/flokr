# Setting up flokr

flokr is one Rust binary that runs on tmux. If you already have tmux 3.4+ and
Rust 1.88+, installing it is one line:

```sh
cargo install --git https://github.com/stackedlol/flokr --locked
```

The rest of this page goes system by system, then covers agents, the optional
extras, updating and what to do when something is off.

- [What you need](#what-you-need)
- [macOS](#macos)
- [Ubuntu 24.04+, Debian 13+](#ubuntu-2404-debian-13)
- [Ubuntu 22.04, Debian 12](#ubuntu-2204-debian-12)
- [Fedora](#fedora) · [Arch](#arch)
- [On a server, over SSH](#on-a-server-over-ssh)
- [Add an agent](#add-an-agent)
- [Check that it works](#check-that-it-works)
- [Agent logos (optional)](#agent-logos-optional)
- [Optional extras](#optional-extras)
- [Updating](#updating) · [Uninstalling](#uninstalling)
- [Troubleshooting](#troubleshooting)

## What you need

| | |
|---|---|
| System | macOS or Linux, on x86_64 or arm64 |
| tmux | 3.4 or newer. Check with `tmux -V`; flokr refuses an older one and says so |
| Rust | 1.88 or newer, only to build it. Check with `rustc -V` |
| An agent | [Claude Code](https://github.com/anthropics/claude-code) by default. Any program that runs in a terminal works |
| A terminal | One with 24-bit colour: Ghostty, iTerm2, kitty, WezTerm and Alacritty all have it |

The greeting and the CPU graph are drawn in braille dots, which some fonts draw
faint. If they look thin, try another monospace font; Fira Code draws them well.

## macOS

```sh
brew install tmux
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
. "$HOME/.cargo/env"
cargo install --git https://github.com/stackedlol/flokr --locked
```

No Homebrew? Get it from [brew.sh](https://brew.sh). Its installer also brings
Apple's command line tools, which Rust needs to link; without Homebrew, install
them with `xcode-select --install`.

## Ubuntu 24.04+, Debian 13+

The same steps work on Kali, Pop!\_OS, Linux Mint 22 and anything else built on
these releases. Their tmux is new enough.

```sh
sudo apt update
sudo apt install -y tmux build-essential curl
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
. "$HOME/.cargo/env"
cargo install --git https://github.com/stackedlol/flokr --locked
```

Rust comes from rustup rather than apt, because apt's `rustc` is older than 1.88
on most releases.

## Ubuntu 22.04, Debian 12

These ship tmux 3.2a and 3.3a, so build a current tmux first. It installs to
`/usr/local/bin`, which comes before the system's copy on `PATH`:

```sh
sudo apt update
sudo apt install -y build-essential pkg-config bison libevent-dev libncurses-dev curl
v=3.8a   # the newest is listed at https://github.com/tmux/tmux/releases
curl -LO https://github.com/tmux/tmux/releases/download/$v/tmux-$v.tar.gz
tar xzf tmux-$v.tar.gz && cd tmux-$v
./configure && make && sudo make install
cd .. && hash -r && tmux -V
```

Then Rust and flokr:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
. "$HOME/.cargo/env"
cargo install --git https://github.com/stackedlol/flokr --locked
```

[Homebrew on Linux](https://brew.sh) is the other way to get a new tmux:
`brew install tmux`.

## Fedora

Fedora 40 and newer ship tmux 3.4 or later.

```sh
sudo dnf install -y tmux gcc
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
. "$HOME/.cargo/env"
cargo install --git https://github.com/stackedlol/flokr --locked
```

## Arch

The same steps work on Manjaro and EndeavourOS.

```sh
sudo pacman -S --needed tmux base-devel
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
. "$HOME/.cargo/env"
cargo install --git https://github.com/stackedlol/flokr --locked
```

## On a server, over SSH

Install flokr on the machine the agents run on, with the steps for its system
above. Then connect and start it in a project:

```sh
ssh devbox
cd ~/code/my-project && flokr
```

`ctrl+b q` detaches. The agents keep working after you disconnect, and `flokr`
brings you back, from any machine.

- A server has no desktop to put a banner on and usually no audio player, so
  alerts arrive as the terminal bell, which your own terminal shows or sounds.
- If your own terminal is running tmux, that tmux takes `ctrl+b` first. Press it
  twice to reach flokr, or connect from a plain terminal tab.

Windows has not been tested. flokr may work under WSL 2 by following the
Ubuntu steps; reports are welcome.

## Add an agent

`ctrl+b n` starts Claude Code by default:

```sh
curl -fsSL https://claude.ai/install.sh | bash     # or: brew install --cask claude-code
claude                                              # once, to log in
```

Any other terminal agent works the same way. Codex, for example:

```sh
curl -fsSL https://chatgpt.com/codex/install.sh | sh
```

Then, after your first `flokr` run has written `~/.config/flokr/config.toml`,
point the default at it and give it a table:

```toml
default_agent = "codex"

[agents.codex]
cmd = "codex"
```

Agent types are shell commands with optional environment variables. The
[usage guide](usage.md#agents) has more examples, including Claude Code on
another provider's endpoint.

## Check that it works

```sh
tmux -V                       # tmux 3.4 or newer
flokr --version
cd ~/code/my-project && flokr
```

flokr opens a space named after the directory, on its greeting. Any key gives
you a shell, and `ctrl+b n` starts an agent beside it. `flokr config` prints
where every file lives. The [usage guide](usage.md) covers the rest.

flokr runs its own tmux server (`tmux -L flokr`) with its own config, so your
`~/.tmux.conf` and any tmux sessions you already have are left alone.

## Agent logos (optional)

Without anything extra, the sidebar marks each agent with a Unicode character.
For real logos, install the icon font from
[herdr-icon-agent-ui](https://github.com/qintmb/herdr-icon-agent-ui).

On **macOS**:

```sh
curl -fLo ~/Library/Fonts/HerdrAgentIconsMax-Regular.ttf \
  https://github.com/qintmb/herdr-icon-agent-ui/raw/main/dist/HerdrAgentIconsMax-Regular.ttf
```

Then set `icons = "font"` in `~/.config/flokr/config.toml`. macOS has no
fontconfig for flokr to ask whether the font is there, so it has to be told.

On **Linux**:

```sh
mkdir -p ~/.local/share/fonts
curl -fLo ~/.local/share/fonts/HerdrAgentIconsMax-Regular.ttf \
  https://github.com/qintmb/herdr-icon-agent-ui/raw/main/dist/HerdrAgentIconsMax-Regular.ttf
fc-cache -f
```

On Linux, the default `icons = "auto"` finds the font from there.

Then tell your terminal to draw the logo block with that font.

Ghostty (`~/.config/ghostty/config`, or
`~/Library/Application Support/com.mitchellh.ghostty/config` on macOS):

```ini
font-family = "JetBrains Mono"          # your usual font, first
font-family = "Herdr Agent Icons Max"
font-codepoint-map = U+E1A0-U+E1B0="Herdr Agent Icons Max"
```

kitty (`~/.config/kitty/kitty.conf`):

```
symbol_map U+E1A0-U+E1B0 Herdr Agent Icons Max
```

WezTerm (`~/.wezterm.lua`):

```lua
config.font = wezterm.font_with_fallback { 'JetBrains Mono', 'Herdr Agent Icons Max' }
```

Other terminals often find an installed font on their own. If the logos come
out as boxes, set `icons = "text"`.

## Optional extras

None of these are needed. Each adds a little polish, and over SSH or on a
headless machine none of them apply.

| For | macOS | Linux |
|---|---|---|
| Desktop banners | built in | `notify-send` (`libnotify-bin` on Debian and Ubuntu, `libnotify` elsewhere) |
| The chime | built in | `paplay` (`pulseaudio-utils`) or `pw-play` (`pipewire`). `ffplay`, `mpv` and `aplay` also work |
| `grab` to the system clipboard | built in | `wl-clipboard` on Wayland, or `xclip` or `xsel` on X11 |
| Finding the logo font | `icons = "font"` | `fontconfig` |

With no audio player, the terminal bell rings instead, and `grab` always copies
to a tmux buffer even without a clipboard tool.

## Updating

```sh
cargo install --git https://github.com/stackedlol/flokr --locked --force
```

The next `flokr` rewrites `~/.config/flokr/tmux.conf` if the new version needs
it. Sidebars that are already open keep running the version they started with.
To restart them on the new one without touching your agents:

```sh
for id in $(tmux -L flokr list-panes -a -F '#{?@flokr_sidebar,#{pane_id},}'); do
  tmux -L flokr respawn-pane -k -t "$id" "$(command -v flokr) _sidebar"
  tmux -L flokr set -p -t "$id" @flokr_sidebar 1
done
```

## Uninstalling

```sh
tmux -L flokr kill-server     # ends every flokr space and agent
cargo uninstall flokr
rm -rf ~/.config/flokr
```

## Troubleshooting

**`flokr: command not found`.** `cargo install` puts flokr in `~/.cargo/bin`.
rustup adds that to your `PATH` for new shells, so open one, or run
`. "$HOME/.cargo/env"`.

**`rustc 1.xx is not supported … flokr requires rustc 1.88`.** Run `rustup update`. If `rustc` came from
your package manager, install rustup and use its Rust instead.

**`linker 'cc' not found`.** Install a C toolchain: `build-essential` (Debian and
Ubuntu), `gcc` (Fedora), `base-devel` (Arch), or `xcode-select --install` (macOS).

**`needs tmux 3.4 or newer`.** Your system's tmux is too old. See
[Ubuntu 22.04, Debian 12](#ubuntu-2204-debian-12).

**`claude not found: install it, or set default_agent`.** The default agent is
Claude Code. Install it, or point `default_agent` at one you have. See
[Add an agent](#add-an-agent).

**`ctrl+b` does nothing, or acts on a different tmux.** You started flokr inside
another tmux, which takes the prefix first. Start flokr from a plain terminal,
or press `ctrl+b` twice.

**Agent logos are boxes or blank.** Set `icons = "text"`, or finish the
[font setup](#agent-logos-optional).

**Colours look banded or wrong.** The terminal lacks 24-bit colour. Try one of
the terminals listed under [What you need](#what-you-need).

**A key does something stale after an update.** `flokr config reset` rewrites
the tmux config.

**The sidebar vanished.** `~/.config/flokr/crash.log` says why. Please
[open an issue](https://github.com/stackedlol/flokr/issues) with it.
