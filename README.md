# flokr

Ultra-minimal command center for a handful of coding agents. If [hamr](https://github.com/codehamr/codehamr)
is the harness, flokr is the orchestration layer: spaces, project tabs, agent panes, and a sidebar that tells
you who is working, blocked, idle or done. It is what [herdr](https://herdr.dev) does, without the parts you
don't need at 4–5 agents.

flokr is one small Rust binary (~850 KB) on top of **tmux**. tmux already does sessions that survive
disconnects, splits, scrollback, mouse, and copy mode, so flokr doesn't. No daemon, no socket API,
no plugins, no telemetry, no accounts.

```
space  = tmux session      (sidebar, top section)
tab    = tmux window       (powerline tabs across the top bar)
agent  = tmux pane         (sidebar, bottom section, with live status)
```

The sidebar is a `spaces` section over an `agents` section, split by a rule.
Space rows read `icon workspace` / `branch`. `«` collapses the sidebar to a strip
of dots; `»` brings it back.

The agents section is [herdr-icon-agent-ui](https://github.com/qintmb/herdr-icon-agent-ui)'s
tree: `space` → `tab` → agent. One line per agent, reading `logo state task`. The
logo is the harness's own mark — 17 of them, on that plugin's Private Use Area
block, so an installed `Herdr Agent Icons Max` renders real logos and every other
terminal gets a Unicode fallback per agent. Every logo is drawn in one faded
white: the logo says *which* harness, the state glyph says *how it is doing*, and
only the state glyph carries colour. The task label is what the agent is actually
on, taken from its own terminal title where it says so, and an idle agent's line
recedes to grey.

A header only appears where it says something. The space header shows up when
more than one space has agents in it; the tab header only when a tab holds more
than one, because a header over a single agent is that agent's line written
twice. The spaces section above takes the rows it has rather than half the pane,
and either section grows a hairline scrollbar only when it has more than it can
show.

The state glyph is a square node orbiting a square path while an agent works — the
four quadrant blocks are its corners, and between them it lights the edge it is
crossing, so the corner it just left is still glowing as the next comes up and
the node reads as travelling rather than jumping. Eight frames in one cell, all
block elements, no font required. Then a held `✓` when work finished while you
were looking elsewhere, and an LED otherwise — amber working, red blocked, mint
done, lilac idle. The orbit runs on wall time, so every sidebar on the server
shows the same frame, and `animate = false` rests it.

The top bar is two rows: tabs across the first, the focused agent and space
summary on the second. The column over the sidebar is left empty and every row
carries the pane edge at the sidebar's boundary column, so the divider runs
unbroken from the very top of the screen. The chrome is transparent, so a
terminal backdrop shows through; setting `panel` to a colour backs the sidebar
and the bar with it instead.

Tabs are laid out like herdr's: one row of filled blocks with no borders, each
sized to its name with two spaces either side and a column of gap between. The
focused one is knocked out of a block of the accent colour; the rest are white on
a quiet fill. `+` and `−` add and close one, clicking a tab focuses it, and
double-clicking renames it. There are no scroll keys: a handful of projects never
overflows the strip, and `prefix Tab` and `prefix 1-9` step between them.

Tab names are yours. `automatic-rename` is off in the generated conf, so a name
outlives whatever runs in the tab: `flokr tab new <name>`, `flokr tab rename
<name>`, `R` in the sidebar, `prefix R` anywhere, or a double-click on the tab.

## Install

```sh
cargo install --path .      # needs tmux ≥ 3.2 on PATH
flokr                       # opens the TUI, creates ~/.config/flokr/{config.toml,tmux.conf}
```

## Use

```
flokr [space]                        open / attach
flokr space new <name> [path]        new space
flokr tab new [name] [path]          new project tab in the current space
flokr tab rename <name>              name the current tab
flokr agent new [name] [-a type] [-c path] [--tab]
flokr agent ls                       name  kind  status  space  tab  pane
flokr agent wait <name>              block until the agent is not working (for chaining agents)
flokr agent send <name> <text…>      type into an agent and press enter
flokr agent read <name> [-n lines]   what's on its screen
flokr agent kill <name>
flokr dagr [run.json]                live DAG of a multi-agent run, in a pane
```

Inside the TUI, prefix is `ctrl+b`:

| key | does |
|---|---|
| `n` / `N` | new agent (`name [type]`) in a split / in a new tab |
| `t` / `c` | new tab (uses the space's path) |
| `T` / `R` | name this tab |
| `S` | new space (`name [path]`) |
| `v` / `-` | split a plain shell |
| `h j k l` `1-9` `Tab` | move between panes / tabs |
| `Space` | jump to the sidebar (`j/k` `enter` `n` `t` `s` `x` `?` `q` there) |
| `x` / `X` | kill pane / tab |
| `q` | detach; everything keeps running. `flokr` reattaches |

In the sidebar: `j/k` move, `enter` jumps, `n`/`N` start an agent, `t` adds a
tab, `T`/`R` names one, `s` adds a space, `d` opens dagr, `x` kills, `<`
collapses, `?` lists keys. Clicking works too — rows, the `new` and `menu`
labels, the `«`, and the tab bar's tabs and buttons.

`new` and `menu` at the foot of the spaces section open popups. `new` offers an
agent, an agent in a new tab, a tab, or a space; `menu` offers renaming this tab,
dagr, settings, which opens `config.toml` in `$EDITOR` beside you, the keybinds
reference, a config reload, and detach. `+` and `m` open them from the keyboard.

Starting an agent takes over the idle shell a fresh space or tab opens with,
rather than splitting beside it and leaving a dead terminal behind.

Spaces and tabs are both built detached and shown only once they are whole:
sidebar first, main pane sized on the way in, then selected. A window built live
is on screen while it is still being split, so the shell draws its prompt and
then has the pane resized under it — and a shell redraws on resize without
clearing what it drew before, which is what used to leave a new tab with a
smeared prompt.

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

## dagr — the run as a graph

`flokr dagr` splits a pane holding a live DAG of a multi-agent run, ported from
[herdr-dagr](https://github.com/aemrebarut/herdr-dagr). Your orchestrator (or any
agent taught the shape) maintains a `run.json` against that project's
[`CONTRACT.md`](https://github.com/aemrebarut/herdr-dagr/blob/main/CONTRACT.md);
flokr only draws it. It never writes run state and never infers structure: if a
fact is not in the document it is not on screen.

```
├─● L3·a1 impl: cli lane                     done       ◆ verified  32m  l3-dev
├↩● L4d·a2 impl: ui against contract  done  ◇ reported  19m  l4-dev  ✗ l4-rev "F1–F5"
├─▘ L5r·a1 review: hardened defaults         working                14m  l5-rev
│ ╰┄○ L5d·a2 fix round: findings from L5r    (future: on fail, ≈)        l5-plan
├─●▘●→⋈ G2 gate: assemble + integration      waits L5r                   orchestrator
```

One line per attempt, drawn like `git log --graph`. A retry is a new row with a
recorded cause, never a repaint. Every completion carries an evidence tier —
`◆ verified · ◇ reported · ≈ heuristic · ! asserted` — so "the agent said done"
never quietly becomes "done". Declared loop policy is drawn in dotted ink and
marked as future; nothing is guessed. A gate is a milestone with a state-bearing
`N→1 ⋈` join in declared input order, placed at the nearest project its inputs
share rather than under whichever one finished last.

Below the graph a rounded, state-coloured inspector follows the cursor without
moving it: identity and status in the top border, task and the most useful
operational signal in the body, actor, timing and model in the bottom.

```
╭─ L5r·a1 ─────────────────────────────────────────────────── ▘ WORKING ─╮
│ review: hardened defaults verified                                     │
│ progress 2/5 · defaults audit                                          │
╰─ l5-rev ──────────────── 14m… ───────────────────────── [opus5·max] ───╯
```

`j/k` move (`g/G` ends, `ctrl+d/u` half a page), `enter` focuses the pane the
selected attempt records as its locator, `←`/`→` fold and unfold a project into
one `▸ N items` row that keeps its blocked/working/done counts so a fold is never
a hide, `z` folds everything settled, `/` filters by id, title or agent with
`n`/`N` walking matches, `r` reloads, `?` lists keys, `q` quits. The mouse
selects and scrolls. At 146 columns and up an attention queue opens beside the
graph, worst first. The file is watched, so a producer's next write redraws it.

The run file is found beside the pane's own directory — `run.json`,
`.dagr/run.json`, `dagr/run.json` — or named outright: `flokr dagr path/to/run.json`.

## Files

```
~/.config/flokr/config.toml   sidebar width, default agent, agent types, icons, colors, spaces
~/.config/flokr/tmux.conf     generated once, then yours. `flokr config reset` regenerates it.
tmux -L flokr                 the server flokr uses; plain tmux commands against it work as usual
```

`tmux.conf` is generated once and then yours to edit, but it carries a version
stamp: when a flokr release needs something new in there, the next run rewrites
it. `flokr config reset` does the same by hand.

Colors live in a `[theme]` table of hex strings and feed both the sidebar and the
generated tmux config, so changing `accent` restyles the focused tab and the
selected row together. `accent`, `line` and `border` are white — the focused tab,
the sidebar rules and the pane borders. `icon` is the one faded white every agent
logo is drawn in. `panel` backs the sidebar and the bar when set, and leaves them
transparent when empty. `tab` is the quiet fill behind an unfocused tab and the
bar's buttons. The defaults are the `pastel` theme from the life-os pi vault
taken to white, and panes are left transparent so a terminal backdrop shows
through. Space names may contain dots; tmux rewrites them in its own session
names, so flokr keeps the name you typed as a display label.

`icons` picks how agent logos are drawn: `auto` uses the font when fontconfig
finds `Herdr Agent Icons Max` and falls back to Unicode marks otherwise, `font`
and `text` force one, `none` drops the logo cell. For real logos, install the
font from [herdr-icon-agent-ui](https://github.com/qintmb/herdr-icon-agent-ui)'s
`dist/` and map its block in your terminal — in Ghostty:

```ini
font-family = "Herdr Agent Icons Max"
font-codepoint-map = U+E1A0-U+E1B0="Herdr Agent Icons Max"
```
