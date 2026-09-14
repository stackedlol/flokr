# flokr

Ultra-minimal command center for a handful of coding agents. If [hamr](https://github.com/codehamr/codehamr)
is the harness, flokr is the orchestration layer: spaces, project tabs, agent panes, and a sidebar that tells
you who is working, blocked, idle or done. It is what [herdr](https://herdr.dev) does, without the parts you
don't need at 4–5 agents.

flokr is one small Rust binary (~700 KB) on top of **tmux**. tmux already does sessions that survive
disconnects, splits, scrollback, mouse, and copy mode, so flokr doesn't. No daemon, no socket API,
no plugins, no telemetry, no accounts.

```
space  = tmux session      (sidebar, top section)
tab    = tmux window       (powerline tabs across the top bar)
agent  = tmux pane         (sidebar, bottom section, with live status)
```

The sidebar follows herdr's layout: a `spaces` section over an `agents` section,
each opening with its own rule. Space rows read `icon workspace` / `branch`; agent rows read
`icon workspace · tab` / `agent`. The dot is the status — filled for working,
blocked and done, hollow for idle. `«` collapses the sidebar to a strip of
dots; `»` brings it back.

The top bar is three rows, with the wordmark centred over the sidebar and one tab
per project beside it. The wordmark is
`flokr` set in Snell Roundhand Black and resolved onto braille cells, the same
treatment and the same face as the `hamr` wordmark, with one diagonal pink →
lilac → mint gradient sweeping across both. `tools/braille.py` regenerates it.

The chrome is transparent, so a terminal backdrop shows through it. Setting
`panel` to a colour backs the sidebar and the bar with it instead, for a busy
backdrop. Every row of the bar carries the pane edge at the sidebar's boundary
column, so the divider runs unbroken from the very top of the screen.

A highlight sweeps the wordmark every few seconds and rests between passes, the
same shimmer the pi vault's header runs, with the gradient staying put so the
mark reads as catching the light. Only the sidebar that is actually on screen
paints it, one tmux call per frame, and `animate = false` turns it off.

Tabs are laid out like herdr's: one row of filled blocks with no borders, each
sized to its name with two spaces either side and a column of gap between. The
focused one is knocked out of a block of the accent colour; the rest are white on
a quiet fill. `+` and `−` add and close one, and clicking a tab focuses it. There
are no scroll keys: a handful of projects never overflows the strip, and `prefix
Tab` and `prefix 1-9` step between them. The third row ends with the focused
agent, the space, and its tab count.

## Install

```sh
cargo install --path .      # needs tmux ≥ 3.2 on PATH
flokr                       # opens the TUI, creates ~/.config/flokr/{config.toml,tmux.conf}
```

## Use

```
flokr [space]                        open / attach
flokr space new <name> [path]        new space
flokr tab new [path]                 new project tab in the current space
flokr agent new [name] [-a type] [-c path] [--tab]
flokr agent ls                       name  kind  status  space  tab  pane
flokr agent wait <name>              block until the agent is not working (for chaining agents)
flokr agent send <name> <text…>      type into an agent and press enter
flokr agent read <name> [-n lines]   what's on its screen
flokr agent kill <name>
```

Inside the TUI, prefix is `ctrl+b`:

| key | does |
|---|---|
| `n` / `N` | new agent (`name [type]`) in a split / in a new tab |
| `t` / `c` | new tab (asks for a path / uses the space's path) |
| `S` | new space (`name [path]`) |
| `v` / `-` | split a plain shell |
| `h j k l` `1-9` `Tab` | move between panes / tabs |
| `Space` | jump to the sidebar (`j/k` `enter` `n` `t` `s` `x` `?` `q` there) |
| `x` / `X` | kill pane / tab |
| `q` | detach; everything keeps running. `flokr` reattaches |

In the sidebar: `j/k` move, `enter` jumps, `n`/`N` start an agent, `t` adds a
tab, `s` adds a space, `x` kills, `<` collapses, `?` lists keys. Clicking works
too — rows, the `new` and `menu` labels, the `«`, and the tab bar's tabs and
buttons.

`new` and `menu` at the foot of the spaces section open popups. `new` offers an
agent, an agent in a new tab, a tab, or a space; `menu` offers settings, which
opens `config.toml` in `$EDITOR` beside you, the keybinds reference, a config
reload, and detach. `+` and `m` open them from the keyboard.

Starting an agent takes over the idle shell a fresh space or tab opens with,
rather than splitting beside it and leaving a dead terminal behind. Windows are
built sidebar first, with the main pane sized on the way in, so a shell prompt is
not redrawn once per resize on the way to the final layout.

Nothing asks a question. Creating takes a default and closing just closes: a
space is a tmux session and an agent is a pane, both cheap to open again. `n` starts an agent of the default type named
after its directory, `s` opens a space on the directory you are in, `t` adds a
tab. The capital key is the one that prompts for a name: `a`/`A` for an agent,
`S` for a space, `T` for a tab elsewhere. Only destructive keys confirm.

## Agents

Agent types are shell commands plus optional env in `~/.config/flokr/config.toml`:

```toml
[agents.claude]              # Claude Code on your Anthropic login
cmd = "claude"

[agents.deepseek]            # Claude Code UI, DeepSeek backend, $DEEPSEEK_API_KEY
cmd = "claude"
[agents.deepseek.env]
ANTHROPIC_BASE_URL = "https://api.deepseek.com/anthropic"
ANTHROPIC_AUTH_TOKEN = "$DEEPSEEK_API_KEY"
ANTHROPIC_MODEL = "deepseek-flash[1m]"

[agents.hamr]
cmd = "codehamr"
```

Status comes from what is on screen, like herdr's screen manifests: a spinner line
(`✶ Baking… (1m 24s`) or "esc to interrupt" means **working**; a permission or confirm dialog means
**blocked**; an agent that finished while you were looking at another tab is **done** until you view it;
otherwise **idle**. Unknown programs are "working" while their screen keeps changing.

## Files

```
~/.config/flokr/config.toml   sidebar width, default agent, agent types, colors, spaces
~/.config/flokr/tmux.conf     generated once, then yours. `flokr config reset` regenerates it.
tmux -L flokr                 the server flokr uses; plain tmux commands against it work as usual
```

Colors live in a `[theme]` table of hex strings and feed both the sidebar and the
generated tmux config, so changing `accent` restyles the focused tab and the
selected row together, and `logo` restyles the wordmark's gradient. The palette
is the `pastel` theme from the life-os pi vault warmed with a bright cream
orange, which carries the working state and opens the wordmark's sweep before it
runs through pink and lilac into mint. `line` and `border` are white, for the
sidebar rules and the pane borders, and
`panel` backs the sidebar and
the bar when set, and leaves them transparent when empty. `tab` is the quiet fill
behind an unfocused tab and the bar's buttons. The defaults are
the `pastel` theme from the life-os pi vault, and panes are left transparent so a
terminal backdrop shows through. Space names may contain dots; tmux rewrites them in its own
session names, so flokr keeps the name you typed as a display label.
