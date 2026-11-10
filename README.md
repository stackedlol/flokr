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
Space rows read `icon workspace` over `tabs branch`, where `tabs` is one square
per tab open in that space, in that space's own dot colour, and the square for
the tab you are in is filled. The section's header is drawn by the top bar, in
the column over the sidebar, so the list starts on the pane's first row instead
of below an empty band. The
`«` up there collapses the sidebar to a strip of dots; the `»` it leaves in the
same corner brings it back, as does `<` / `>` from the keyboard.

A space can have a root: the directory its tabs open in. `flokr space new name path`
gives it one up front; `flokr space new name` makes one without, and `flokr space root
<path>` (or `p` on a space in the sidebar) sets it later, `--clear` takes it away. New
agents and splits stay inside it too: a pane that has wandered out of the root opens
its next split back at the root. A space with a root wears its project's favicon in
place of its dot, found under the usual names (`favicon.svg`, `public/favicon.ico`,
`app/icon.png`, …, or a logo named for the project, like `public/rlty-logo-white.png`),
biggest version first, and drawn in braille: two cells, a 4×4 grid of dots, or three
for a mark that is plainly wide. Of every pattern the dots can make, it shows the one
that looks most like the icon once both are blurred. It is drawn in the space's theme
colour, the one its dot would wear, so every space reads as its own; an icon drawn on a
tile keeps its tile as the cells' background. `flokr space icon <file|none|auto>` picks
a different image, and bare
`flokr space icon` shows the one in use; `favicons = false` keeps the dots.
A logo one line of braille cannot hold can be drawn by hand instead: a `.txt` file of
up to two lines, a character to a cell and no wider than three, its second line
finishing the mark in the blank under it on the tab row. Four dots is all the height
one line has, which leaves no gap between a top row of parts and a bottom one; drawn
across the two, a mark keeps that gap and is still only five dots tall. evolve's
four discs, two by two with a dot between, are `⠰⠆⠶` over `⠘⠃⠑`, the ring the one
drawn half lit.

The agents section is [herdr-icon-agent-ui](https://github.com/qintmb/herdr-icon-agent-ui)'s
tree: `space` → `tab` → agent. An agent's own line is `logo state task`, and
under it hang the space and the tab it runs in, `├─▣ space` over `└─▫ tab`.
The logo is the harness's own mark — 17 of them, on that plugin's
Private Use Area block, so an installed `Herdr Agent Icons Max` renders real
logos and every other terminal gets a Unicode fallback per agent. Every logo is
drawn in one faded white: the logo says *which* harness and the state glyph says
*how it is doing*. The task label is what the agent is actually on, taken from
its own terminal title where it says so, and an idle agent's line recedes to
grey.

The stack under it says *where* it is running, named in full: a nested `▣` for
the space, a hollow `▫` for the tab inside it, each in its own colour —
`space_tag` and `tab_tag`, magenta and cyan by default, kept off the four status
hues so the state glyph still owns those alone. The two hang off the same elbows
`tree` draws a directory's children with, `├─` then `└─`, indented to the logo
and dimmed to the rule's weight, so the stack reads as the agent's row
continuing and colour marks only the names. Every agent carries both, header or
no header: a header groups a run, but the agent's own rows say where *it* is,
without you scrolling up to find out which run it fell under. A line each because they shared one
once and the pair came out as two four-letter stubs — and two stubs of the same
word say nothing at all. The space or tab you are sitting in comes up bold and
the rest recede, hue held either way, so weight says *here* without borrowing a
colour from the tags or the status glyph. Selecting an agent lights the bar down
the whole block, and scrolling keeps that block whole — an agent whose tags fell
off the bottom edge has stopped saying where it runs.

A header only appears where it says something. The space header shows up when
more than one space has agents in it; the tab header only when a tab holds more
than one, because a header over a single agent is that agent's line written
twice. The spaces section above takes the rows it has rather than half the pane,
and either section grows a hairline scrollbar only when it has more than it can
show.

The state glyph is a braille spinner while an agent works — `⠾⠷⠯⠟⠻⠽`, one dot
out of a full cell and the gap travelling clockwise round the rim. Six frames in
one cell at 80 ms, no font required. A frame differs from the next by a single
dot, so the mass stays put and only the hole moves and the cell reads as one
thing turning. Six dots and not braille's eight: a braille cell is fixed at four
rows by two columns, and at four rows the mark is a tall rectangle in a square
cell — dropping the bottom row gives three by two, as near square as a braille
cell gets. Then a held `✓` when work finished while you were looking elsewhere,
and an LED otherwise — amber working, red blocked, mint done, lilac idle. The
spinner runs on wall time, so every sidebar on the server shows the same frame,
and `animate = false` rests it.

Three or more agents working at once in one space are that space's *swarm*,
and the tree draws them as one block. `swarm spawn -n 4` is four agents on one
job, and drawn as four agents with two tag lines each that is twelve rows
saying one thing. It is deliberately not an agent row restyled: it is a card.
A rounded border in the `swarm` hue runs round the members, and the border
does the talking. Its top edge wears ` ⬢ utils `, the space's name, bold when
it is the space under your feet; against the right end sits the harness
logo, once, when every member runs the same one, and the edge runs unbroken
between them. The
members sit between the walls, one line each with no
tags of their own, and their working mark is not the braille spinner but an
arc `◜◠◝◞◡◟` chasing round a ring, phased one step per member so the column
reads as a wave running down the card. At the end of each member's row is
its trace, `⣀⣼⣷⣤`: the last eight polls of what that agent's own screen did,
two to a braille cell — a floor for a screen that held still, a step for a
spinner ticking over in place, the ceiling for output scrolling past — so a
member streaming a diff and one sitting on a tool call look different before
either is read. The trace wears the `graph` hues, banded by height the way the
CPU graph stacks its lines: the first colour at the ceiling, the last on the
floor. The bottom edge closes the card with the tab, ` ▫ haus `;
across tabs it names the word the tabs share (`haus` for `haus`, `haus 1`,
`haus 2`), or counts them when they share nothing, and wears the same
square-per-tab counter a space row does with the tab you are sitting in
filled. Against the right end of that edge is the swarm's age, `4m`, counted
from the poll the block formed on.

While any member works, a beam runs clockwise round the border: a short
bright run with the stroke going heavy under its head, `━` on a light `─`,
and the rest of the border dimmed behind it. The glint is a shape as well as
a shade, so a terminal that draws dim as nothing still shows it move. It laps
in about three seconds, and `animate = false` rests it with the border dim
and light the whole way round. The picked member is marked on the wall
itself, `▌` in the selection hue where the `│` would be, so the cue column
inside is free to say *come here* and never both. A section with more than
it can show grows its hairline scrollbar down the last column, and a card
gives that column up rather than have its wall overwritten by the thumb.

A swarm is only a swarm while it swarms. The block forms when three agents in
a space are working at once, a member that stops falls out of it onto its own
row with a `✓` — the moment one finishes, the shape of the tree tells you so —
and the block dissolves when fewer than three are left, since two is a pair.
A member holds its place through the same three-second gap the bell waits
out, so a spinner line vanishing for a beat while an agent renders a tool
result does not knock it out and back in a second later. A space is the
boundary: two working in one space and two in another are two pairs.

Every card sits at the top of the agents section, above every space's loose
agents, wherever its members fall in the roster. A swarm is the most going on
in the section, and it should not be the thing you scroll to find. The card
names its space on its own top edge, so it needs no header over it, and the
space headers below it count only the agents left loose.

The card is a thing you hold, not only a frame round things you hold. It
comes before its members in `j`/`k` order, and a click on its head or foot
picks the card rather than jumping into one of them. Picked, its head comes up
in the selection's hue, knocked out of its own block the way the focused tab
is, and the message line says what the card takes: `enter prompt · x retire`.
`enter` opens the bottom bar for a prompt that goes to every member — the
same bar `prefix B` opens for a tab, aimed at exactly these panes — and as it
goes out the card's wall lights from the head down, an arrow at the front of
it pointing into the member the prompt has just reached, so a command is seen
to land on every one of them rather than vanish into a popup. A cancelled
prompt lights nothing: the bar marks the sidebar's pane only when it actually
sent. `x` retires the whole swarm, on the second press within three seconds —
an agent closes on one keypress because it is one pane and cheap to open
again, and a swarm is several, so the one keypress that empties a space is
not the one you meant for a member. Members are still selectable like any
agent, `j` from the head steps into the first.

Over the rule that opens the CPU section is the memory gauge, one row: ` ram ⠶⠶⠶⠶⠶⠶⠖⠂⠐        59%`.
The CPU graph says how hard the swarm is driving the machine; this says how
close it is to the wall, which is the one five harnesses each holding a language
server and a test runner can hit without a core going flat out. It is not a bar
with a level on it but a band of dots that fizzes out. Only the two middle dot
rows of each braille cell are used, so it is a slim band through its row
rather than a block the height of it — the thinnest thing that fits inside
the thinnest thing a terminal draws. The fill is solid for the first half of
what is used and then thins — each cell fewer dots than the last, which dots
chosen at random — until it dissolves to nothing at the level, the way a
halftone fades. The dither is re-rolled every 120 ms,
so the solid body holds still and the fringe shimmers like static: a gauge
that is visibly live without a number ticking, and one that says *pressure*
the way a rule with a half-cell on the end never did. `animate = false`
freezes it on one roll.

It wears the CPU graph's colours, not the heat colour: the solid body runs
through `theme.graph` in bands from left to right, so a fuller machine shows
more of the palette, and every fringe cell picks its own hue from the same
list on every roll, so the edge sparkles rather than merely thins. The graph
under it is texture in those hues already, and the gauge is the same texture,
one row of it, with a level. The number at the end is what carries the heat
colour, like the CPU's; past 85% the whole field breathes red on the beat every
other cue in the pane breathes on, because a machine about to swap wants the
same thing an agent stuck on a prompt wants. It is read off the kernel on the
graph's own half-second beat — `host_statistics64` on macOS, counted the way
Activity Monitor counts it, `MemAvailable` on Linux — and `mem = false`
switches it off. It rides just above the rule, so the tree runs down to the
band, the band to the line, and the line to the picture. On a pane too short
for the graph the gauge keeps its row over the rule, since the number fits
where the picture does not.

Under the tree, on the rows the tree does not need, is the CPU graph: a rule, a
`cpu` header carrying the number, and a gotop-style plot of what the swarm is
doing to the machine. Five harnesses compiling, running tests and burning tokens
is the whole point of a swarm, and the one thing the roster never says is how
much of the box is left.

It is drawn in braille, so one terminal cell is two dot columns by four dot rows
and a twenty-five column strip four rows tall is a fifty by sixteen plot — enough
for several lines to keep their own shape, and no font to install. The cores are
split into contiguous groups, one line each, and contiguous is not arbitrary:
the kernel numbers the efficiency cores first on Apple silicon and keeps
hyperthread siblings adjacent on x86, so the lines land on real halves of the
machine. How many lines there are is `theme.graph`, the list of colours itself —
four names is four lines, one name is the machine as a single trace. They are the
bright slots by default, `brightmagenta brightyellow brightgreen brightcyan`,
because the graph is texture rather than text and the four status hues are
already spoken for by the rows above it. A cell several lines cross is drawn in
the colour of whichever put the most dots in it, ties to the line drawn first —
gotop lets the last line drawn win the cell, which hands the picture to one core
the moment two lines run together along the floor.

The scale is absolute, 0 to 100%, never autoscaled: the graph's job is to look
alarming exactly when the machine is in trouble, and a 5% load stretched to fill
the box is a lie told every time nothing is happening. An idle machine draws a
floor, a busy one climbs to the ceiling, and the number in the header carries
the heat colour — the same mint, amber and red the status glyphs use, because a
machine with nothing left wants the same thing an agent that needs you wants.

Sampling is a counter read rather than a subprocess: the per-core tick array out
of the mach kernel on macOS, `/proc/stat` on Linux, microseconds either way and
no crate for it. `top -l 2` sleeps a second to produce its own number and `ps`
sums a decaying average, and the sidebar redraws a dozen times a second beside a
tmux poll that already shells out plenty. Every sample is one dot column, taken
every 500 ms, so a twenty-six column sidebar holds the last half minute — the
span a compile or a test run actually lives in. `cpu = false` switches the graph
off and `cpu_height` sets its rows; so does a short pane, which hands the rows
back to the tree rather than listing two agents under a picture of the CPU. A
collapsed sidebar has no room for the plot and keeps the fact: one eighth-block
at the foot of the strip, filling as the machine does, in the same heat colour.
A platform flokr has no reading for draws nothing at all rather than a flat lie.

The top bar is one row, and it is tabs. It used to be two, with the focused
agent and a space summary along the second, and that second row was a band of
empty bar between the tabs and whatever the pane draws on its first line — a
shell prompt, usually. The summary went with it rather than moving right: it
named the thing you were already looking at, and the sidebar names it better.
The column over the sidebar carries the sidebar's own header — flokr's mark, `⢼⠍`
(the favicon's f, a dot to a pixel), `spaces`, and the `«` against the edge — because that row is taken off the top of the sidebar
whether it uses it or not, and it carries the pane edge at the sidebar's
boundary column, so the divider runs unbroken from the very top of the screen.
Collapsing the sidebar narrows that column with it, and the header becomes the
`»` that reopens it. The chrome is transparent, so a terminal backdrop shows
through; setting `panel` to a colour backs the sidebar and the bar with it
instead.

Tabs are laid out like herdr's: one row of filled blocks with no borders, each
sized to its name with two spaces either side and a column of gap between. The
focused one is knocked out of a block of the accent colour; the rest are white on
a quiet fill. `+` and `−` add and close one. There are no scroll keys: a handful
of projects never overflows the strip, and `prefix Tab` and `prefix 1-9` step
between them.

A tab is both the way to a project and the way to act on it, and which one a
click means is decided by where you already are. Click another tab and you
simply go there — that click was you on your way, and a menu over contents you
have not seen yet is a menu in the way. Click the tab you are already on and it
is the tab itself you meant: its menu drops beneath it, herdr's gesture. So the
first visit is a plain tab switch and every click after it is a menu, without a
mode or a modifier to remember. `#{window_active}` is the whole test — in a
status binding the format target is the tab under the mouse rather than the one
you are in, so the flag reads as "you were already here".

The menu hangs off the tab's own column rather than off the middle of the
screen, and the tab stays lit under it, so an open menu reads as belonging to
the tab you clicked. It sticks: the button coming back up leaves it open, and it
closes on a pick, on `q` or `esc`, or on a click anywhere else. Inside it are
`rename tab` and `move to space`, then the three things a tab is for — `new agent`, `new agent in a
tab`, `new tab` — then `new space` on `s`, the same bar as `prefix s`, then
`dagr`, then `close tab`, each with its own key. Right-
click opens it on any tab without waiting to be asked twice, since a right-click
is already "act on this", and `prefix w` opens it under the focused tab without
the mouse. Clicks on the `+` and `−` buttons, on the bare bar past the last tab
and on the summary row below stay what they were. There is no double-click
rename any more: a menu that opens on a click never sees the second one, which
is why `rename tab` is the first item in it.

`move to space` opens the bottom bar on every other space, and enter carries the
tab there — agents, sidebar and scrollback with it, since a tab is a tmux window
and tmux moves the whole thing. You go with it, switching over before it leaves,
so moving a space's last tab closes that space without taking your client down
with it. `flokr tab move <space>` does the same from a shell.

Closing a space's last tab ends that space and puts you in the space you were
in last, rather than dropping you out of flokr: tmux's default is to detach a
client whose session ends, and the generated conf turns that off with
`detach-on-destroy off`. The last tab of your only space has nowhere to go, so
`close tab`, `−`, `prefix X` and `flokr tab close` open a fresh tab in that space
before closing it, and flokr stays on screen.

Tab names are yours. `automatic-rename` is off in the generated conf, so a name
outlives whatever runs in the tab: `flokr tab new <name>`, `flokr tab rename
<name>`, `R` in the sidebar, `prefix R` anywhere, or `rename tab` in the tab's
own menu.

## Install

```sh
cargo install --path . --locked   # needs Rust ≥ 1.88 and tmux ≥ 3.2 on PATH
flokr                             # opens the TUI, creates ~/.config/flokr/{config.toml,tmux.conf}
```

macOS and Linux (x86_64 and arm64) are both supported. On Debian, Ubuntu or
Kali, the toolchain comes from rustup rather than apt, whose `rustc` is
usually older than 1.88:

```sh
sudo apt update && sudo apt install -y tmux build-essential git curl
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
. "$HOME/.cargo/env"              # or open a new shell; puts ~/.cargo/bin on PATH
git clone <this repo> flokr && cd flokr
cargo install --path . --locked
flokr
```

The rest is optional and only adds polish: `libnotify-bin` (`notify-send`) for
desktop banners, `pulseaudio-utils` or `pipewire` for the chime (the terminal
bell rings without either), `wl-clipboard`, `xclip` or `xsel` for `grab` to
reach the system clipboard (it always lands in a tmux buffer), and
`fontconfig` so flokr can tell whether the agent-logo font is installed. Over
ssh or on a headless box none of them are needed.

Working on flokr itself, `./scripts/reload` is the one command after an edit.
flokr is three copies of itself at once and `cargo build` refreshes none of
them: the binary on PATH, a generated tmux.conf whose every binding names that
binary by absolute path, and the sidebar panes, each frozen at the image it
started from. `reload` installs, regenerates the conf into the running server,
and respawns every sidebar — so what you changed is what your hands are on.

## Use

```
flokr [space]                        open / attach
flokr space                          pick a space: the ones open, then projects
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
| `t` / `c` / `T` | new tab: asks for a name, empty; enter alone takes the space's folder name |
| `T` / `R` | name this tab |
| `s` | spaces: pick one, open or not |
| `S` | new space, named (`name [path]`) |
| `v` / `-` | split a plain shell |
| `h j k l` `1-9` `Tab` | move between panes / tabs |
| `Space` | jump to the sidebar (`j/k` `enter` `n` `t` `s` `x` `?` `q` there) |
| `w` | this tab's menu, under its tab |
| `x` / `X` | kill pane / tab |
| `q` | detach; everything keeps running. `flokr` reattaches |

In the sidebar: `j/k` move, `enter` jumps, `n`/`N` start an agent, `t` adds a
tab (named in the bar), `T`/`R` names one, `s` picks a space, `d` opens dagr, `x` kills, `<`
collapses, `?` lists keys. Clicking works too — rows, the `new` and `menu`
labels, the `«`, and the tab bar's tabs and buttons.

`x` on an agent closes it on one press; `x` on a space asks for a second within
three seconds, as it does for a swarm, because a space is every tab and agent in
it. And the sidebar never runs a paste: every key there does something, so a
screenshot path dropped on it used to read as `n`, `x`, `q` and start agents and
close sessions as fast as it arrived. It hands the paste on instead. A terminal
drops a file on the focused pane, not the one under the pointer, and the sidebar
has focus every time you click a row in it — so a screenshot dragged onto an
agent's prompt kept landing here. Now it goes to the agent in this tab (the one
you were last in, if there are two), bracketed as if it had been dropped there,
out of scrollback first if that pane was scrolled back, and focus follows it.
A drop of several files arrives as that many images. tmux itself discards a
paste sent to a pane in copy mode, so a scrolled-back pane returns to its prompt
when the terminal loses focus, ready for a file dragged in from another app.
A bracketed paste goes on whole; a terminal that does not bracket hands one over
as a burst of keys, and three or more in one breath counts as a paste too — only
a held `j` or `k` is trusted as keys. Should the
sidebar ever die on a panic, `~/.config/flokr/crash.log` says why.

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

Almost nothing asks a question. Creating takes a default and closing just closes: a
space is a tmux session and an agent is a pane, both cheap to open again. `n` starts an agent of the default type named
after its directory. The capital key is the one that prompts for
a name: `a`/`A` for an agent, `S` for a space. Only destructive keys confirm.

A tab is the exception: `t`, `c`, `T`, the `+` button and the menu's `new tab`
all open the name bar, and it opens empty rather than pre-filled with the
folder's name, because a tab is named for what you are about to do in it. Enter
on nothing still takes the folder's name, so the bar costs one keypress when
the default was what you wanted; `esc` makes no tab at all.

Spaces get the one exception, because opening one and making one are the same
thing to want and were two different acts to perform: closing a space is a row
and a key, and creating one was a name and an absolute path typed blind into a
bar. `s` opens a picker instead — every space you have, then every project you
don't, filtered as you type, newest first. Enter goes there, making the space
first when there isn't one yet. The projects come from looking one level up from
the directories flokr already knows, so the spaces you keep open are what teach
it where the rest of them live and there is no list of roots to maintain.

The picker closes spaces too. `ctrl+x` (or `delete`) on an open space asks for
a second press within three seconds, as `x` does in the sidebar, then closes it
and drops the row while the list stays open, so tidying up several is one bar.
Closing the space you are in moves you onto another first, so the client stays
attached. A project row has no space behind it, so there is nothing there to close.

Whatever you type is a row of its own, above the rest. A path is the directory
it names — one field, so a path with a space in it survives, and a directory
nobody listed is still a space. A bare word is a space called that, on the
directory the bar was opened from, and the row says which directory that is
rather than assuming it. Between them there is nothing you can type into this
bar that it has no answer for, which is the whole job of the row: a picker whose
list came up empty and whose enter key did nothing was not a way to make a
space, it was a way to find out you could not.

Every prompt and every picker is a bar along the bottom edge — full width, no
border, anchored to the last row, like a `:` line — never a box in the middle of
the screen. Naming something is three rows: the title, the line you type on, and
a hint. A picker is the same bar with its list stacked above the prompt, so the
matches hang off what you are typing rather than floating a screen away from it.

And it is as tall as its list and no taller. tmux has no idea how many spaces
there are, so a key binding could only name a number, and ten rows for a list of
one is a slab of empty bar with a line of text at the bottom of it. flokr counts
the rows first and opens the bar at that height, so one space is four rows and
reads like renaming a tab, and a screenful of projects is eight rows and a
scrollbar. Nothing in between is ever padding.

## The greeting

A cold `flokr` builds every space with its main pane on the greeting rather
than a shell, so what you attach to is the mark and not a prompt that drew
itself before anyone was watching. It is hamr's startup header worn by flokr:
the lowercase f cut two cells wide with its shaft run on past the baseline and
ground to a point, beside `flokr` set in Snell Roundhand Black and resolved
onto braille cells. Both wear hamr's pink → lilac → mint diagonal, which
sweeps and settles over three seconds while a shine crosses it, then catches
the light every few seconds after. Behind it a field of ` .:` resolves out of
nothing: a glow centred on the mark, roughed with noise and put through an
ordered dither onto the character grid — the texture hamr bakes into its
backdrop, computed live here for the pane's own size.

Under the lockup, the week: tokens and prompts by the hour for the last seven
days, read straight out of Claude Code's own session logs (`~/.claude/projects`)
and drawn as two braille lines over a row of day names. Each line is scaled to
its own peak, so the two share a plot on shape. Under that, cards for the three
projects those logs were most recently written in that are not already spaces:
`←` `→` and `1`–`3` pick one, `enter` opens a space on it and switches you
there, and any other key takes the greeting down and puts your login shell in
its place — the greeting *becomes* the shell, so the pane never notices.

The logs run to a gigabyte, so what each file added to the week is cached in
`~/.config/flokr/usage-cache.json` against the file's length; a log is
append-only, so the next greeting scans only what was written since. A cold
cache reads in about half a second, in the background, while the mark is
already up.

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

## Alerts

The premise of a swarm is that you are not watching any of these panes, so the
one moment worth pulling you back is when an agent stops needing the CPU and
starts needing you. flokr says so with a banner and a chime.

The hard part is not making noise, it is refusing to. A status read off a screen
is a guess about a program drawing as fast as it can — an agent's spinner line
drops out for a beat whenever it renders a tool result, scrolls a long diff past
the last row, or hands one turn to the next, and every one of those looks exactly
like finishing if you only look once. A chime you have learned to ignore is worth
less than no chime, so an alert has to earn itself four times over:

- **It was really working.** Two consecutive polls of a spinner, not one frame.
  A pane that has never been prompted has nothing to finish, so an agent sitting
  at its own prompt all afternoon stays silent, and so does one you only just spawned.
- **It has really stopped.** Three agreeing polls — three seconds of a pane that
  has genuinely gone quiet. A prompt rings after two, because a blocked agent is
  burning your wall-clock and a confirm dialog is static text, not the tail of a stream.
- **It is an agent.** Only the harnesses flokr can actually read. The test for a
  foreign program is "its screen changed lately", which makes `vim` holding still
  for three seconds indistinguishable from an agent finishing.
- **Nobody has said it already.** Once per run of work, server-wide. Every window
  carries its own sidebar and every sidebar watches every pane, so the bell goes to
  the oldest live one and the alert is recorded on the pane itself — six open tabs
  is still one ding, and closing that tab hands the bell on rather than doubling it.

You are never told about a pane you are looking at, and a run you watched end will
not ring later. A squad finishing together lands as one banner and one chime rather
than five overlapping copies of the same sound.

### The ready trail

A chime is gone the second it has played, and a banner is gone the second you
wave it away — but the agent is still sitting there waiting, and by then you are
three tabs over. So everything that stopped while you were elsewhere leaves a
trail you can follow back to it, and every mark on that trail is the same mark:

```
 agents              ✓2 ●1 ▸     the tray: two finished, one stuck, click it
▸ §  ✓ shipped the parser fix    the row breathes until you go and look
   ├─▣ flokr
   └─▫ build
```

- **The row** wears a `▸` in the column the selection bar uses, in its own status
  hue, breathing on the same wall clock every sidebar on the server shares — five
  tabs pulsing out of step would read as five separate emergencies. It is the only
  thing in the pane that moves without an agent moving it.
- **Its space** wears one too, so a collapsed space still says it is holding
  something, and so does the four-column collapsed strip: the sidebar you shrank
  to a line of dots is the one most likely to be the only flokr left on screen.
- **The tray** on the agents header keeps the running count — finished in one hue,
  stuck in the other — on the one line that stays put however far the list has
  scrolled. Click it to land on the first one; click again for the next.
- **`c`** does the same from the keyboard, cycling in list order, and says
  `nothing waiting` when the trail is clear.
- **The tab itself** wears a `✓`, or a `●` if something in it is stuck, in the
  strip along the top — which is the part that matters, because the strip is on
  screen in every tab. A tab holding both marks asks for the stuck one first. The
  news reaches whichever tab you are actually looking at without you opening a
  sidebar at all.

Every one of them clears the instant you land on the pane, together with the held
`✓` and the alert recorded on it: a cue you have already answered is just a thing
that blinks.

flokr ships no audio. Drop a file in `~/.config/flokr/sounds/` and it plays it:

```
~/.config/flokr/sounds/done.mp3      an agent finished
~/.config/flokr/sounds/blocked.mp3   an agent stopped on a prompt
~/.config/flokr/sounds/notification.mp3   both, if you'd rather have one sound
```

`mp3`, `wav`, `aiff`, `m4a`, `ogg` and `flac`, played by `afplay` on macOS and
`paplay`/`pw-play`/`ffplay`/`mpv`/`aplay` on Linux. With nothing there flokr falls
back to a chime the OS already ships. `sound_path` in `config.toml` points at one
file for everything, `sound = false` keeps the banner and drops the noise, and
`notify = false` turns the whole thing off. `flokr ding` plays the current sound
and prints where it came from.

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
~/.config/flokr/config.toml   sidebar width, default agent, agent types, icons, colors, cpu graph, spaces
~/.config/flokr/tmux.conf     generated once, then yours. `flokr config reset` regenerates it.
~/.config/flokr/sounds/       done.* and blocked.* — the alert chimes. flokr ships none.
~/.config/flokr/usage-cache.json   what each session log added to the greeting's week; safe to delete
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
transparent when empty. `bar` and `bar_text` are the bottom command bar's own
pair, and the one place flokr fills rather than inheriting: colour 0, the darkest
slot in the terminal's theme, under the terminal's own cream foreground, so a
prompt reads as a bar rather than as the pane under it with a cursor on. `tab` is
the quiet fill behind an unfocused tab and the bar's buttons. `graph` is the CPU
graph's list of line colours, and its length is how many lines the graph draws. The defaults are the `pastel` theme from the life-os pi vault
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
