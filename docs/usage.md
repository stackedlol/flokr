# Using flokr

Commands, keys and the config file. Installing is in [setup](setup.md); why
the screen looks the way it does is in [how it works](how-it-works.md).

## Quick start

```sh
cd ~/code/my-project
flokr
```

The first run writes `~/.config/flokr/config.toml` and opens a space named after the directory, on flokr's
greeting. From there:

1. **Any key** turns the greeting into a shell.
2. **`ctrl+b n`** starts an agent (Claude Code by default). Do it again for a second one beside it.
3. **Watch the sidebar.** Each agent shows working, blocked, done or idle. One that finishes or stops on a
   prompt while you are elsewhere gets a banner, a chime and a `▸` that leads you back to it.
4. **`ctrl+b s`** opens another space (any project directory), **`ctrl+b t`** adds a tab.
5. **`ctrl+b q`** detaches. Everything keeps running; `flokr` brings you back.

Not on Claude Code? Set `default_agent` in `~/.config/flokr/config.toml` to `hamr`, `deepseek`, or a type of
your own (see [Agents](#agents)).

flokr runs its own tmux server (`tmux -L flokr`) with its own config, so your `~/.tmux.conf` and any tmux
sessions you already have are left alone. Start it from a plain terminal: inside another tmux, that one takes
`ctrl+b` first.

## Commands

```
flokr [space]                      open or attach (creates a space for this directory on first run)
flokr space                        pick a space: the open ones, then projects
flokr space new [name] [path]      new space (no name: this directory; no path: no root yet)
flokr space root [path|--clear]    show or set the current space's root, where its tabs open
flokr space icon [file|auto|none]  the image the space wears (auto: the root's favicon)
flokr space ls | rm <name>
flokr tab new [name] [path]        new project tab in the current space
flokr tab rename <name>            name the current tab
flokr tab move [space]             move the current tab to another space
flokr tab close                    close the current tab (the last one is replaced)
flokr agent new [name] [-a type] [-c path] [--tab]
flokr agent ls                     name  kind  status  space  tab  pane
flokr agent wait <name> [--timeout secs]   block until it is not working (for chaining agents)
flokr agent send <name> <text…>    type into an agent and press enter
flokr agent read <name> [-n lines] what is on its screen
flokr agent kill <name>
flokr agent log <name> [--off]     capture its output to ~/.config/flokr/logs/
flokr swarm ls                     what a selector matches, before you fire
flokr swarm spawn -n 4 [--name w] [-a type] [--tab-each]
flokr swarm send <text…>           prompt every matched agent
flokr swarm wait [--timeout secs]  block until none of them are working
flokr swarm kill                   retire them (selector required)
  selectors: --all --space <s> --tab <t> -a <type> --status <s> --name <sub>
  with none of those, a swarm command means the agents in this tab
flokr snapshot [ls] | save [name] | restore [name]
flokr jump                         filter every space, tab and agent; go there
flokr grab [agent]                 paths and urls from its scrollback
flokr dagr [run.json]              live DAG of a multi-agent run, in a pane
flokr split -h|-v                  plain shell pane
flokr focus                        toggle sidebar / main pane
flokr config [reset]               show paths (reset rewrites tmux.conf)
flokr ding [done|blocked]          play the alert, and say where it came from
flokr --help | --version
```

## Keys

The prefix is `ctrl+b`, tmux's own.

| prefix, then | does |
|---|---|
| `n` / `N` | new agent of the default type, in a split / in a new tab |
| `a` | new agent, asking for `name [type]` |
| `t` / `c` / `T` | new tab, asking for its name (enter alone takes the folder's name) |
| `R` / `,` | rename this tab |
| `s` / `S` | pick a space, open or not / new space, asking for `name [path]` |
| `v` / `-` | split a plain shell beside / below |
| `h j k l`, `H J K L` | move between panes, resize them |
| `1`–`9`, `Tab` | go to a tab, next tab |
| `z` | zoom the pane |
| `w` | this tab's menu, under its tab |
| `f` / `g` | jump anywhere / grab paths and urls from the scrollback |
| `B` | prompt every agent in this tab at once |
| `Space` | jump to the sidebar and back |
| `x` / `X` | kill pane / close tab |
| `[` | copy mode, to scroll back |
| `q` | detach; everything keeps running, `flokr` reattaches |
| `?` | every binding |

In the sidebar: `j`/`k` move, `enter` jumps, `n`/`N` start an agent, `a`/`A` ask for its name first,
`t` adds a tab, `T`/`R` rename this one, `s`/`S` pick or make a space, `p` sets a space's root, `c` goes to
the next agent waiting on you, `d` opens dagr, `x` kills, `<` collapses, `m` and `+` open the menus, `?`
lists keys. Clicking works too: rows, the `new` and `menu` labels, the `«`, and the tab bar's tabs and
buttons.

## Configuration

Everything lives in `~/.config/flokr/`:

```
~/.config/flokr/config.toml   sidebar width, default agent, agent types, icons, colors, cpu graph, spaces
~/.config/flokr/tmux.conf     generated once, then yours. `flokr config reset` regenerates it.
~/.config/flokr/sounds/       done.* and blocked.*: the alert chimes. flokr ships none.
~/.config/flokr/snapshots/    saved layouts, from `flokr snapshot save`
~/.config/flokr/usage-cache.json   what each session log added to the greeting's week; safe to delete
~/.config/flokr/crash.log     why the sidebar died, should it ever panic
tmux -L flokr                 the server flokr uses; plain tmux commands against it work as usual
```

`tmux.conf` is generated once and then yours to edit, but it carries a version
stamp: when a flokr release needs something new in there, the next run rewrites
it. `flokr config reset` does the same by hand.

### Agents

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

[agents.codex]               # any program that runs in a terminal works
cmd = "codex"
```

The table name is what you type (`flokr agent new -a codex`, or `default_agent =
"codex"` to make `ctrl+b n` start it). Before it starts an agent, flokr checks
that the program is installed and says so if it is not.

Status comes from what is on screen, like herdr's screen manifests: a spinner line
(`✶ Baking… (1m 24s`) or "esc to interrupt" means **working**; a permission or confirm dialog means
**blocked**; an agent that finished while you were looking at another tab is **done** until you view it;
otherwise **idle**. Unknown programs are "working" while their screen keeps changing.

flokr knows the screens and logos of `claude`, `codex`, `opencode`, `gemini`,
`aider`, `goose`, `amp`, `cursor-agent`, `copilot`, `grok`, `kimi`, `pi`,
`hermes` and `codehamr`. It recognises them by the program running in the
pane, so one you start by hand in a plain split shows up too.

### Colours

Colours live in a `[theme]` table and feed both the sidebar and the generated
tmux config, so changing `accent` restyles the focused tab and the selected row
together. They are ANSI names, the same ones tmux uses (`default`, `red`,
`brightblack`, `colour0`–`colour255`), not hex, so flokr wears your terminal's own
palette and follows it when you change theme. The generated `config.toml` lists
every key with its default. `panel` backs the sidebar and the bar when set, and
leaves them transparent when empty. `bar` and `bar_text` are the bottom command
bar's own pair, and the one place flokr fills rather than inheriting: colour 0,
the darkest slot in the terminal's theme, under the terminal's own foreground,
so a prompt reads as a bar rather than as the pane under it with a cursor on.
`graph` is the CPU graph's list of line
colours, and its length is how many lines the graph draws. Space names may
contain dots; tmux rewrites them in its own session names, so flokr keeps the
name you typed as a display label.

### Alerts

`notify` puts up a desktop banner and `sound` plays a chime when an agent
finishes or stops on a prompt; the two are independent. Drop your own sounds in
`~/.config/flokr/sounds/` as `done.<ext>` and `blocked.<ext>` (mp3, wav, aiff,
m4a, ogg or flac; `notification.<ext>` covers both), or point `sound_path` at
one file for every alert. With none of yours, flokr uses a sound the system
already has (Glass on macOS, the freedesktop set on Linux), and with nothing to
play it, the terminal bell. `flokr ding` plays the current alert and prints
every file and player it found.

### Agent logos

`icons` picks how agent logos are drawn: `auto` uses the font when fontconfig
finds `Herdr Agent Icons Max` and falls back to Unicode marks otherwise, `font`
and `text` force one, `none` drops the logo cell. Installing the font and
mapping it in your terminal is in [setup](setup.md#agent-logos-optional).
