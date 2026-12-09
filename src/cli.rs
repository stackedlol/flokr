//! Commands. The sidebar calls the same functions, so there is one code path.

use crate::config::{self, Config};
use crate::status::{self, Status};
use crate::tmux::{self, Pane};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

pub const HELP: &str = "\
flokr — ultra-minimal agent command center on tmux

  flokr [space]                      open (creates spaces from config on first run)
  flokr space                        pick a space: open ones, then projects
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
  flokr agent wait <name> [--timeout secs]   block until not working
  flokr agent send <name> <text…>    type into an agent and press enter
  flokr agent read <name> [-n lines]
  flokr agent kill <name>
  flokr agent log <name> [--off]     capture this agent's output to a file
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

  agent types come from ~/.config/flokr/config.toml (claude, deepseek, hamr, …)
  creating never prompts; the capital key is the one that asks for a name
  in the TUI: prefix ctrl+b, then  n agent · N agent in tab · t tab · R name tab · s space · q detach · ? keys
";

pub struct Args {
    pub pos: Vec<String>,
    pub opts: HashMap<String, String>,
    pub flags: HashSet<String>,
}

pub fn parse(argv: Vec<String>) -> Args {
    parse_with(argv, &[])
}

/// `extra` names options that take a value for this command only. `--tab` is a
/// bare flag to `agent new` but carries a tab name to `swarm`, so the set of
/// value-taking options cannot be global.
pub fn parse_with(argv: Vec<String>, extra: &[&str]) -> Args {
    let mut a = Args { pos: vec![], opts: HashMap::new(), flags: HashSet::new() };
    let value_opts: Vec<&str> =
        ["-t", "-a", "-c", "-n", "--timeout"].iter().copied().chain(extra.iter().copied()).collect();
    let mut it = argv.into_iter();
    while let Some(x) = it.next() {
        if value_opts.contains(&x.as_str()) {
            if let Some(v) = it.next() {
                a.opts.insert(x, v);
            }
        } else if x.starts_with('-') && x.len() > 1 {
            a.flags.insert(x);
        } else {
            a.pos.push(x);
        }
    }
    a
}

pub fn run(argv: Vec<String>) -> Result<(), String> {
    let a = parse(argv.clone());
    // swarm's selectors take values; re-read the line now that the command is
    // known, so no other command's flags change meaning.
    let a = match a.pos.first().map(String::as_str) {
        Some("swarm") => parse_with(argv, &["--space", "--tab", "--status", "--name"]),
        _ => a,
    };
    // `-q` means a tmux key binding started us, through `run-shell`. tmux pipes
    // everything such a command writes — stdout and stderr alike — into the
    // active pane and drops it into view mode, so a printed id buries the shell
    // the binding just opened under a copy-mode overlay reading `@12`. Say
    // nothing on success, and put a failure on the status line instead, which
    // is where a message belongs.
    let quiet = a.flags.contains("-q");
    match dispatch(a) {
        Err(e) if quiet => {
            let _ = tmux::run(&["display-message", &format!("flokr: {e}")]);
            Ok(())
        }
        r => r,
    }
}

fn dispatch(a: Args) -> Result<(), String> {
    let quiet = a.flags.contains("-q");
    // Flags never reach the command word, so without this `flokr --help`
    // fell through to "open" and attached the TUI instead of answering.
    // `-h` is only help on its own: `flokr split -h` means horizontal.
    let bare = a.pos.is_empty();
    if a.flags.contains("--help") || (bare && a.flags.contains("-h")) {
        print!("{HELP}");
        return Ok(());
    }
    if a.flags.contains("--version") || (bare && a.flags.contains("-V")) {
        println!("flokr {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let cmd = a.pos.first().map(String::as_str).unwrap_or("open");
    let sub = a.pos.get(1).map(String::as_str).unwrap_or("");
    let rest: Vec<String> = a.pos.iter().skip(2).cloned().collect();
    match cmd {
        "help" => { print!("{HELP}"); Ok(()) }
        "version" => { println!("flokr {}", env!("CARGO_PKG_VERSION")); Ok(()) }
        "_tidy" => {
            // A shell redraws its prompt on resize without clearing the old one,
            // so a pane built before the client attached carries a stale copy.
            // Redraw each shell once, then mark it so a later attach is untouched.
            // The wait lets the resize that follows the attach land first.
            std::thread::sleep(Duration::from_millis(400));
            for p in tmux::panes().iter().filter(|p| !p.sidebar && !p.tidied) {
                if status::kind(p).is_none() {
                    let _ = tmux::run(&["send-keys", "-t", &p.pane_id, "C-l"]);
                }
                tmux::set_pane_opt(&p.pane_id, "@flokr_tidied", "1");
            }
            Ok(())
        }
        // The popup closes the instant this returns and takes stderr with it,
        // so a failed prompt has to say so on the status line or not at all.
        "_ask" => ask(sub, &rest).map_err(|e| {
            let _ = tmux::run(&["display-message", &format!("flokr: {e}")]);
            e
        }),
        // What the sidebar would draw for a file, or for a directory's own
        // favicon. No tmux needed: this is for trying an icon out.
        "_favicon" => {
            let arg = config::expand_tilde(if sub.is_empty() { "." } else { sub });
            let dir = std::path::Path::new(&arg).is_dir();
            let (f, m) = crate::favicon::find(if dir { &arg } else { "" }, if dir { "" } else { &arg })
                .ok_or_else(|| format!("{arg}: no favicon flokr can read"))?;
            print!("{}", crate::favicon::ansi(&m));
            println!("{}", f.display());
            Ok(())
        }
        "_sidebar" => { let cfg = ensure_setup()?; crate::sidebar::run(cfg) }
        "_hello" => { let cfg = ensure_setup()?; crate::hello::run(cfg) }
        "_dagr" => {
            let cfg = ensure_setup()?;
            let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
            let path = crate::dagr::find(a.pos.get(1).map(String::as_str), &cwd)?;
            crate::dagr::run(cfg, path)
        }
        "dagr" => {
            ensure_setup()?;
            dagr_pane(a.opts.get("-t").map(String::as_str), a.pos.get(1).map(String::as_str))
        }
        "config" => config_cmd(sub),
        "ding" => {
            let cfg = ensure_setup()?;
            crate::notify::test(&cfg, sub)
        }
        "open" => open(if sub.is_empty() { None } else { Some(sub) }),
        "space" => {
            let cfg = ensure_setup()?;
            match sub {
                "new" => {
                    let (name, path) = split_name_line(&rest.join(" "));
                    let s = match name.is_empty() {
                        false => space_new(&cfg, &name, path.as_deref())?,
                        true => space_here(&cfg, a.opts.get("-t").map(String::as_str))?,
                    };
                    // Switch to it. space_here returns an existing space when
                    // one already covers this path, so without this the key
                    // does nothing at all and reads as broken.
                    let _ = tmux::run(&["switch-client", "-t", &format!("{s}:")]);
                    if !quiet { println!("{s}"); }
                    Ok(())
                }
                // Bare `flokr space` is the picker, the way bare `flokr` is
                // the UI: spaces you have over projects you don't, enter to go.
                "pick" | "open" | "" => crate::pick::spaces(&cfg),
                "ls" => {
                    for s in tmux::sessions() {
                        let br = status::git_branch(&s.path).unwrap_or_default();
                        println!("{}\t{}\t{}\t{}", s.label, s.path, br, if s.attached { "attached" } else { "" });
                    }
                    Ok(())
                }
                "root" | "cd" => {
                    let s = space_of(a.opts.get("-t").map(String::as_str))?;
                    match rest.first().map(String::as_str) {
                        _ if a.flags.contains("--clear") => space_root(&s.name, None)?,
                        None => println!("{}", if s.path.is_empty() { "(no root)".into() } else { s.path }),
                        Some("none") => space_root(&s.name, None)?,
                        Some(_) => space_root(&s.name, Some(&rest.join(" ")))?,
                    }
                    Ok(())
                }
                "icon" => {
                    let s = space_of(a.opts.get("-t").map(String::as_str))?;
                    match rest.first().map(String::as_str) {
                        None => {
                            match crate::favicon::find(&s.path, &s.icon) {
                                Some((f, m)) => {
                                    print!("{}", crate::favicon::ansi(&m));
                                    println!("{}", f.display());
                                }
                                None => println!("(no icon: the space wears its dot)"),
                            }
                        }
                        Some(_) => space_icon(&s.name, &rest.join(" "))?,
                    }
                    Ok(())
                }
                "rm" => {
                    let name = rest.first().ok_or("space rm <name>")?;
                    let s = resolve_space(name).ok_or_else(|| format!("no space '{name}'"))?;
                    tmux::run(&["kill-session", "-t", &format!("{}:", s.name)]).map(|_| ())
                }
                _ => Err(format!("unknown: space {sub}")),
            }
        }
        "tab" => {
            let cfg = ensure_setup()?;
            match sub {
                "new" | "" => {
                    // `name [path]` may arrive as one string from tmux command-prompt,
                    // or as several words when the name has spaces in it.
                    let (name, path) = split_name_line(&rest.join(" "));
                    let w = tab_new(
                        &cfg,
                        a.opts.get("-t").map(String::as_str),
                        Some(&name),
                        path.as_deref(),
                    )?;
                    if !quiet { println!("{w}"); }
                    Ok(())
                }
                "rename" | "name" => {
                    let name = rest.join(" ");
                    let w = tab_rename(a.opts.get("-t").map(String::as_str), &name)?;
                    if !quiet { println!("{w}"); }
                    Ok(())
                }
                "close" | "rm" => tab_close(&cfg, a.opts.get("-t").map(String::as_str)),
                // No space named: pick one, which is what the tab menu opens.
                "move" | "mv" => {
                    let p = resolve_any(a.opts.get("-t").map(String::as_str))?;
                    let to = rest.join(" ");
                    let to = match to.trim() {
                        "" => match crate::pick::move_to(&cfg, &p.session, &p.window_name)? {
                            Some(s) => s,
                            None => return Ok(()),
                        },
                        t => tmux::sessions()
                            .into_iter()
                            .find(|s| s.name == t || s.label == t)
                            .map(|s| s.name)
                            .ok_or_else(|| format!("no space {t}"))?,
                    };
                    tab_move(&p, &to)?;
                    if !quiet { println!("{to}"); }
                    Ok(())
                }
                _ => Err(format!("unknown: tab {sub}")),
            }
        }
        "agent" => {
            let cfg = ensure_setup()?;
            match sub {
                "new" => {
                    // `name [type]` may arrive as one string from tmux command-prompt,
                    // or as several words when the name has spaces in it.
                    let (n, k) = split_agent_line(&cfg, &rest.join(" "));
                    let name = Some(n).filter(|n| !n.is_empty());
                    let kind = a.opts.get("-a").cloned().or(k);
                    let id = agent_new(
                        &cfg,
                        name.as_deref(),
                        kind.as_deref(),
                        a.opts.get("-t").map(String::as_str),
                        a.opts.get("-c").map(String::as_str),
                        a.flags.contains("--tab"),
                    )?;
                    if !quiet { println!("{id}"); }
                    Ok(())
                }
                "ls" | "" => {
                    let sessions = tmux::sessions();
                    for (p, kind, st) in agent_list() {
                        let space = sessions.iter().find(|s| s.name == p.session).map_or(p.session.as_str(), |s| s.label.as_str());
                        println!("{}\t{}\t{}\t{}\t{}\t{}", display_name(&p, &sessions), kind, st.label(), space, p.window_name, p.pane_id);
                    }
                    Ok(())
                }
                "wait" => {
                    let name = rest.first().ok_or("agent wait <name>")?;
                    let timeout = a.opts.get("--timeout").and_then(|t| t.parse().ok()).unwrap_or(3600u64);
                    let start = Instant::now();
                    loop {
                        let p = find_agent(name)?;
                        let kind = status::kind(&p).unwrap_or_else(|| "shell".into());
                        let st = status::classify(&kind, &tmux::screen(&p.pane_id), false);
                        if st != Status::Working {
                            println!("{}", st.label());
                            return Ok(());
                        }
                        if start.elapsed() > Duration::from_secs(timeout) {
                            return Err("timeout".into());
                        }
                        std::thread::sleep(Duration::from_secs(1));
                    }
                }
                "send" => {
                    let name = rest.first().ok_or("agent send <name> <text>")?;
                    let p = find_agent(name)?;
                    agent_send(&p, &rest[1..].join(" "))
                }
                "read" => {
                    let name = rest.first().ok_or("agent read <name>")?;
                    let p = find_agent(name)?;
                    let n = a.opts.get("-n").cloned().unwrap_or_else(|| "40".into());
                    println!("{}", tmux::run(&["capture-pane", "-p", "-t", &p.pane_id, "-S", &format!("-{n}")])?);
                    Ok(())
                }
                "log" => {
                    let name = rest.first().ok_or("agent log <name> [--off]")?;
                    let p = find_agent(name)?;
                    agent_log(&p, a.flags.contains("--off"), quiet)
                }
                "kill" => {
                    let name = rest.first().ok_or("agent kill <name>")?;
                    let p = find_agent(name)?;
                    tmux::run(&["kill-pane", "-t", &p.pane_id]).map(|_| ())
                }
                _ => Err(format!("unknown: agent {sub}")),
            }
        }
        "jump" => {
            let cfg = ensure_setup()?;
            crate::pick::jump(&cfg)
        }
        "grab" => {
            let cfg = ensure_setup()?;
            crate::pick::grab(&cfg, rest.first().map(String::as_str).or(Some(sub)).filter(|s| !s.is_empty()))
        }
        "snapshot" => {
            let cfg = ensure_setup()?;
            let name = rest.first().map(String::as_str).unwrap_or("last");
            match sub {
                "save" => {
                    let at = crate::snapshot::save(name)?;
                    if !quiet { println!("{}", at.display()); }
                    Ok(())
                }
                "restore" => crate::snapshot::restore(&cfg, name, quiet),
                "ls" | "" => crate::snapshot::list(),
                _ => Err(format!("unknown: snapshot {sub}")),
            }
        }
        "swarm" => {
            let cfg = ensure_setup()?;
            let sel = crate::swarm::Sel::from(&a)?;
            match sub {
                "spawn" => crate::swarm::spawn(
                    &cfg,
                    a.opts.get("-n").and_then(|n| n.parse().ok()).unwrap_or(2),
                    a.opts.get("-a").map(String::as_str),
                    a.opts.get("--name").map(String::as_str),
                    a.flags.contains("--tab-each"),
                    quiet,
                ),
                "send" => crate::swarm::send(&sel, &rest.join(" "), quiet),
                "wait" => crate::swarm::wait(
                    &sel,
                    a.opts.get("--timeout").and_then(|t| t.parse().ok()).unwrap_or(3600),
                    quiet,
                ),
                "kill" => crate::swarm::kill(&sel, quiet),
                "ls" | "" => crate::swarm::list(&sel),
                _ => Err(format!("unknown: swarm {sub}")),
            }
        }
        "split" => {
            ensure_setup()?;
            let p = resolve_main(a.opts.get("-t").map(String::as_str))?;
            let dir = if a.flags.contains("-v") { "-v" } else { "-h" };
            tmux::run(&["split-window", dir, "-t", &p.pane_id, "-c", &within_root(&p)]).map(|_| ())
        }
        "focus" => {
            ensure_setup()?;
            focus(a.opts.get("-t").map(String::as_str))
        }
        // The « / » in the bar over the sidebar.
        "_side" => {
            ensure_setup()?;
            toggle_side(a.opts.get("-t").map(String::as_str))
        }
        // The bindings for the pickers, which have to be measured before they
        // are opened. See `pick_popup`.
        "_popup" => {
            let cfg = ensure_setup()?;
            pick_popup(&cfg, sub, a.opts.get("-t").map(String::as_str))
        }
        // `flokr <space>`, as the help has always promised: a word that is no
        // command but names a space, open or in the config, opens it.
        other if !other.starts_with('_')
            && (resolve_space(other).is_some()
                || ensure_setup().is_ok_and(|c| c.spaces.iter().any(|s| s.name == other))) =>
        {
            open(Some(other))
        }
        other => Err(format!("unknown command or space: {other}\n{HELP}")),
    }
}

// ── setup ────────────────────────────────────────────────────────────

pub fn ensure_setup() -> Result<Config, String> {
    let dir = config::dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if !config::path().exists() {
        std::fs::write(config::path(), config::DEFAULT_TOML).map_err(|e| e.to_string())?;
    }
    let cfg = config::load()?;
    let conf = std::fs::read_to_string(tmux::conf_path()).unwrap_or_default();
    let exe_ok = conf
        .lines()
        .find_map(|l| l.strip_prefix("# flokr-exe: "))
        .map(|p| std::path::Path::new(p).exists())
        .unwrap_or(false);
    let version_ok = conf
        .lines()
        .find_map(|l| l.strip_prefix("# flokr-conf: "))
        .and_then(|v| v.trim().parse::<u32>().ok())
        .map(|v| v >= CONF_VERSION)
        .unwrap_or(false);
    if !exe_ok || !version_ok {
        write_tmux_conf(&cfg)?;
        // A running server keeps the bindings it read at startup, so a rewrite
        // on disk changes nothing until someone reloads it. Load it now: an
        // upgrade that fixes a key binding should fix it in the session you are
        // already sitting in.
        if tmux::server_running() {
            let _ = tmux::run(&["source-file", &tmux::conf_path().to_string_lossy()]);
        }
    }
    Ok(cfg)
}

/// Bumped whenever the shipped tmux.conf template changes in a way an existing
/// file has to pick up. `ensure_setup` rewrites anything older, because a conf
/// that predates a feature silently disables it — the tab strip and tab naming
/// both live in there. Hand edits survive as long as the stamp is current.
const CONF_VERSION: u32 = 21;

/// The flokr binary, quoted for a shell command line.
pub fn exe_quoted() -> String {
    shell_quote(&exe())
}

fn exe() -> String {
    std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| "flokr".into())
}

/// The tab strip, copied from herdr's: one row of filled blocks, no borders,
/// each tab its name with two spaces either side, a column of gap between them.
/// The focused tab is knocked out of a block of the accent colour; the rest are
/// white on a quiet fill. No top-level comma may appear inside `#{W:a,b}`,
/// hence one attribute per `#[]`.
fn tab_strip(cfg: &Config) -> String {
    let t = &cfg.theme;
    let range = "#[range=window|#{window_index}]";
    // Unfocused: the label in the terminal's own foreground over its own
    // background — which is exactly how kitty draws an inactive tab, cream on
    // near-black, rather than a dimmed label.
    // `@flokr_ready` is the sidebar's mark for a tab holding an agent that
    // stopped while you were elsewhere — and it carries the glyph itself
    // rather than a flag, because `#{?x,y,z}` is all commas and no top-level
    // comma may appear inside `#{W:a,b}`. An unflagged tab expands it to
    // nothing and draws exactly as it always did.
    let off = format!(
        "{range}#[fg={}]#[bg={}]  #{{@flokr_ready}}#{{window_name}}  #[fg=default]#[bg={}]#[norange] ",
        t.text, t.panel_bg(), t.panel_bg()
    );
    // Focused: reverse video. Filling with a named colour would either vanish
    // into the background or fight the terminal's theme, and reverse is the one
    // block that is always the right two colours.
    let on = format!(
        "{range}#[reverse]  #{{@flokr_ready}}#{{window_name}}  #[noreverse]#[fg=default]#[bg={}]#[norange] ",
        t.panel_bg()
    );
    format!("#{{W:{off},{on}}}")
}

/// The sidebar's header, drawn in the bar's own top row.
///
/// tmux gives the status bar the top row of the screen, which used to mean an
/// empty row above a sidebar whose header then started below it. The header
/// lives up here instead: the name on the left, the « that shuts the sidebar
/// against the pane edge, and the list starting on the sidebar's very first
/// row. `@flokr_shut` is the sidebar's own word for how wide it is now — a
/// window option, so the bar can read it from whichever pane is active — and
/// a shut sidebar is four columns holding nothing but the » that reopens it.
///
/// Both branches are exactly as wide as the pane beneath them, so `{{EDGE}}`
/// lands on the pane edge either way. One attribute per `#[]`: a comma inside
/// a `#{?a,b,c}` branch ends the branch.
fn side_head(cfg: &Config) -> String {
    format!("#{{?@flokr_shut,{},{}}}", side_shut(&cfg.theme), side_open(cfg))
}

/// flokr's own mark: favicon.svg's f, one braille dot to each of its 4×4
/// pixels, the same cut a space's favicon gets in the sidebar. Each cell wears
/// the stop of the favicon's gradient it sits under, pink into lilac.
const GLYPH: [(char, &str); 2] = [('\u{28bc}', "#f2a8c4"), ('\u{280d}', "#c5b6e3")];

/// Open: the mark, the name, and the « against the pane edge.
/// `sidebar_width` columns.
fn side_open(cfg: &Config) -> String {
    let t = &cfg.theme;
    let mark: String = GLYPH.iter().map(|(ch, hue)| format!("#[fg={hue}]{ch}")).collect();
    let name = " spaces";
    // " « " is the click target — three columns, the same reach the mark had
    // when it was drawn in the pane. One column ahead of the mark, so it
    // clears the edge as the name used to.
    let gap = (cfg.sidebar_width as usize).saturating_sub(1 + GLYPH.len() + name.chars().count() + 3);
    format!(
        "#[bg={}] {mark}#[fg={}]#[bold]{name}#[nobold]{}{}",
        t.panel_bg(),
        t.text,
        " ".repeat(gap),
        toggle(t, "\u{ab}")
    )
}

/// Shut: the width of the strip, holding the » that reopens it.
fn side_shut(t: &config::Theme) -> String {
    let pad = (crate::sidebar::COLLAPSED_W as usize).saturating_sub(3);
    format!("#[bg={}]{}{}", t.panel_bg(), toggle(t, "\u{bb}"), " ".repeat(pad))
}

/// The « / » itself: a range, so a click on it reaches `_side`.
fn toggle(t: &config::Theme, glyph: &str) -> String {
    format!(
        "#[range=user|side]#[fg={}]#[bg={}] {glyph} #[norange]#[fg=default]#[bg={}]",
        t.dim,
        t.panel_bg(),
        t.panel_bg()
    )
}

/// A clickable button on the strip, styled like herdr's scroll and new-tab keys.
fn button(t: &config::Theme, name: &str, glyph: &str) -> String {
    format!(
        "#[range=user|{name}]#[fg={}]#[bg={}] {glyph} #[fg=default]#[bg={}]#[norange] ",
        t.dim, t.tab, t.panel_bg()
    )
}

/// The dropdown a tab drops when you click it.
///
/// A tab is both the way to a project and the way to act on it, so clicking one
/// focuses it and hangs everything it can do underneath: tmux places the menu
/// with `-x W`, that tab's own column in the strip, and `-y S`, the row under
/// the bar, so the menu belongs to the tab you clicked rather than to the
/// screen. The tab is selected first and stays lit while the menu is open.
///
/// Items are name, key, command, and an empty name is a rule between groups.
/// Each command is single-quoted so tmux keeps the `#{}` in it for the moment
/// the item is picked, when the target is this tab.
fn tab_menu() -> String {
    let exe = exe();
    // `-q` because a menu item goes through run-shell too, which would pipe a
    // printed window id into the pane it just opened.
    let run = |args: &str| format!("'run-shell \"{exe} -q {args}\"'");
    let ask = |what: &str| {
        format!("'display-popup -B -w 100% -h 3 -x 0 -y \"#{{client_height}}\" -E \"{exe} _ask {what}\"'")
    };
    // `-b` because the picker is a display-popup, which blocks until it closes.
    let pick = |what: &str| format!("'run-shell -b \"{exe} -q _popup {what} -t #{{pane_id}}\"'");
    let items: [(&str, &str, String); 10] = [
        ("rename tab", "r", ask("rename")),
        ("move to space", "m", pick("move")),
        ("", "", String::new()),
        ("new agent", "n", run("agent new -t #{pane_id}")),
        ("new agent in a tab", "N", run("agent new --tab -t #{pane_id}")),
        ("new tab", "t", ask("tab")),
        // The space bar `prefix s` opens: type a name for a new space, or pick a project.
        ("new space", "s", pick("space")),
        ("dagr", "d", run("dagr -t #{pane_id}")),
        ("", "", String::new()),
        ("close tab", "x", run("tab close -t #{pane_id}")),
    ];
    // -O is what makes it stick: without it a menu opened by a mouse binding
    // closes on the button coming back up, so a plain click would open and
    // shut it in one gesture and only a press-and-drag could ever pick an item.
    let mut s = String::from("display-menu -O -T \"#[align=centre] #{window_name} \" -x W -y S");
    for (name, key, cmd) in items {
        if name.is_empty() {
            s.push_str(" \"\"");
        } else {
            s.push_str(&format!(" \"{name}\" {key} {cmd}"));
        }
    }
    s
}

fn write_tmux_conf(cfg: &Config) -> Result<(), String> {
    let t = &cfg.theme;
    // The column over the sidebar carries the sidebar's own header, and the
    // pane edge is drawn at the sidebar's boundary column, so the divider
    // carries on up through the bar to the very top of the screen.
    let add = format!("{}{}", button(t, "addtab", "+"), button(t, "deltab", "\u{2212}"));
    let text = format!(
        "# flokr-exe: {}\n# flokr-conf: {CONF_VERSION}\n{}",
        exe(),
        include_str!("flokr.tmux.conf")
    )
        .replace("{{TABS}}", &tab_strip(cfg))
        .replace("{{ADD}}", &add)
        .replace("{{TABMENU}}", &tab_menu())
        .replace("{{EXE}}", &exe())
        .replace("{{CONF}}", &tmux::conf_path().to_string_lossy())
        .replace("{{SIDEHEAD}}", &side_head(cfg))
        .replace("{{EDGE}}", &format!("#[fg={}]#[bg={}]{}", t.border, t.panel_bg(), '\u{2502}'))
        .replace("{{INK}}", &t.ink)
        .replace("{{TEXT}}", &t.text)
        .replace("{{DIM}}", &t.dim)
        .replace("{{LINE}}", &t.line)
        .replace("{{SEL}}", &t.sel)
        .replace("{{TAB}}", &t.tab)
        .replace("{{BORDER_ACTIVE}}", &t.border_active)
        .replace("{{BORDER}}", &t.border)
        .replace("{{FAINT}}", &t.faint)
        .replace("{{PANEL}}", t.panel_bg())
        .replace("{{BAR_TEXT}}", &t.bar_text)
        .replace("{{BAR}}", t.bar_bg())
        .replace("{{ACCENT}}", &t.accent);
    std::fs::write(tmux::conf_path(), text).map_err(|e| e.to_string())
}

fn config_cmd(sub: &str) -> Result<(), String> {
    let cfg = ensure_setup()?;
    if sub == "reset" {
        write_tmux_conf(&cfg)?;
        if tmux::server_running() {
            let _ = tmux::run(&["source-file", &tmux::conf_path().to_string_lossy()]);
        }
        println!("rewrote {}", tmux::conf_path().display());
    }
    println!("config  {}", config::path().display());
    println!("tmux    {}", tmux::conf_path().display());
    println!("socket  tmux -L {}", tmux::SOCKET);
    println!("agents  {}", cfg.agents.keys().cloned().collect::<Vec<_>>().join(", "));
    println!("server  {}", if tmux::server_running() { "running" } else { "stopped" });
    Ok(())
}

// ── open / spaces / tabs ─────────────────────────────────────────────

fn open(space: Option<&str>) -> Result<(), String> {
    tmux::check_version()?;
    let cfg = ensure_setup()?;
    let mut sessions = tmux::sessions();
    if sessions.is_empty() {
        // A cold start: every space is built now, and each one's main pane
        // greets rather than prompts, so what you attach to is the mark and
        // not a shell that drew itself before anyone was watching. The first
        // key turns it into the login shell.
        let hello = format!("exec {} _hello", exe_quoted());
        if cfg.spaces.is_empty() {
            let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
            let name = basename(&cwd.to_string_lossy());
            space_new_with(&cfg, &name, Some(&cwd.to_string_lossy()), Some(&hello))?;
        } else {
            for s in &cfg.spaces {
                space_new_with(&cfg, &s.name, Some(&s.path), Some(&hello))?;
            }
        }
        sessions = tmux::sessions();
    }
    let target = match space {
        Some(s) => match resolve_space(s) {
            Some(found) => found.name,
            None => match cfg.spaces.iter().find(|x| x.name == s) {
                Some(sp) => space_new(&cfg, &sp.name, Some(&sp.path))?,
                None => return Err(format!("no space '{s}' (flokr space new {s} <path>)")),
            },
        },
        None => sessions.first().map(|s| s.name.clone()).ok_or("no spaces")?,
    };
    // Typed in a flokr pane, an attach nests flokr inside itself: a screen of
    // sidebars, each mirroring the one around it. Here is already attached,
    // so go to the space instead, or say so when none was named.
    if tmux::inside() {
        if space.is_none() {
            println!("already in flokr: ctrl+b s switches spaces, ctrl+b q detaches");
            return Ok(());
        }
        return tmux::run(&["switch-client", "-t", &format!("{target}:")]).map(|_| ());
    }
    tmux::attach(&target)
}

pub fn basename(p: &str) -> String {
    std::path::Path::new(p.trim_end_matches('/'))
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "space".into())
}

fn abs_path(p: &str) -> Result<String, String> {
    let p = config::expand_tilde(p);
    let pb = std::fs::canonicalize(&p).map_err(|e| format!("{p}: {e}"))?;
    Ok(pb.to_string_lossy().into_owned())
}

/// tmux rewrites `.` and `:` in session names, so the name it knows may differ
/// from what the user typed. Match either.
pub fn resolve_space(name: &str) -> Option<tmux::Session> {
    let want = tmux_name(name);
    tmux::sessions()
        .into_iter()
        .find(|s| s.label == name || s.name == name || s.name == want)
}

fn tmux_name(name: &str) -> String {
    name.trim().replace([':', '.'], "_")
}

/// Open a space on the directory of `target` (default: the current pane),
/// named after it. Switches to the existing one if that directory is already open.
pub fn space_here(cfg: &Config, target: Option<&str>) -> Result<String, String> {
    let p = resolve_any(target)?;
    let path = abs_path(&p.path)?;
    if let Some(s) = tmux::sessions().into_iter().find(|s| s.path == path) {
        return Ok(s.name);
    }
    space_new(cfg, &basename(&path), Some(&path))
}

pub fn space_new(cfg: &Config, label: &str, path: Option<&str>) -> Result<String, String> {
    space_new_with(cfg, label, path, None)
}

/// `space_new`, with a say in what the main pane runs. `None` is the login
/// shell; a cold `open` passes the greeting, which becomes that shell itself.
fn space_new_with(cfg: &Config, label: &str, path: Option<&str>, cmd: Option<&str>) -> Result<String, String> {
    let label = label.trim().to_string();
    let name = tmux_name(&label);
    if name.is_empty() {
        return Err("space needs a name".into());
    }
    if let Some(s) = resolve_space(&label) {
        return Ok(s.name);
    }
    // No path is a space with no root yet: its shell starts here, and its
    // tabs open wherever the pane they come from is, until `space root` says.
    let root = match path.map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) => Some(abs_path(p)?),
        None => None,
    };
    let path = match &root {
        Some(p) => p.clone(),
        None => std::env::current_dir().map_err(|e| e.to_string())?.to_string_lossy().into_owned(),
    };
    // Build at the size the window will actually be, so nothing has to resize
    // later: an attached client's size if there is one, otherwise this
    // terminal's, since the client about to attach is almost always this one.
    // This runs from inside the bottom bar as often as not, and a popup is
    // three rows tall: `client_size` answers for the client either way, and the
    // terminal's own size is only worth taking when it is plausibly a terminal.
    let (w, h) = tmux::client_size()
        .or_else(|| crossterm::terminal::size().ok().filter(|(w, h)| *w > 40 && *h > 12))
        .unwrap_or((220, 60));
    let first: Vec<String> = [
        "new-session", "-d", "-s", &name, "-c", &path, "-n", &basename(&path),
        "-x", &w.to_string(), "-y", &h.to_string(),
    ].iter().map(|s| s.to_string()).collect();
    build_window(cfg, &first, &path, cmd, &[])?;
    if let Some(root) = &root {
        tmux::run(&["set-option", "-t", &format!("{name}:"), "@flokr_path", root])?;
    }
    tmux::run(&["set-option", "-t", &format!("{name}:"), "@flokr_label", &label])?;
    Ok(name)
}

/// The space `target` (a pane, default the current one) belongs to.
fn space_of(target: Option<&str>) -> Result<tmux::Session, String> {
    let p = resolve_any(target)?;
    tmux::sessions().into_iter().find(|s| s.name == p.session).ok_or_else(|| format!("no space for {}", p.pane_id))
}

/// Give a space its root, or take it away. Tabs opened from here on start
/// there; what is already open stays where it is.
pub fn space_root(session: &str, path: Option<&str>) -> Result<(), String> {
    let t = format!("{session}:");
    match path.map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) => {
            let p = abs_path(p)?;
            if !std::path::Path::new(&p).is_dir() {
                return Err(format!("{p}: not a directory"));
            }
            tmux::run(&["set-option", "-t", &t, "@flokr_path", &p]).map(|_| ())
        }
        None => tmux::run(&["set-option", "-u", "-t", &t, "@flokr_path"]).map(|_| ()),
    }
}

/// Pick the image a space wears: a file, `none` for the dot, `auto` (or
/// nothing) to go back to the root's own favicon.
pub fn space_icon(session: &str, v: &str) -> Result<(), String> {
    let t = format!("{session}:");
    match v.trim() {
        "" | "auto" => tmux::run(&["set-option", "-u", "-t", &t, "@flokr_icon"]).map(|_| ()),
        "none" => tmux::run(&["set-option", "-t", &t, "@flokr_icon", "none"]).map(|_| ()),
        f => {
            let f = abs_path(f)?;
            if crate::favicon::load(std::path::Path::new(&f)).is_none() {
                return Err(format!("{f}: not an image flokr can read (svg, png, ico)"));
            }
            tmux::run(&["set-option", "-t", &t, "@flokr_icon", &f]).map(|_| ())
        }
    }
}

/// Where something new opened from pane `p` should start: the pane's own
/// directory while that is inside its space's root, the root once it has
/// wandered out. A space with no root leaves the pane's directory alone.
pub fn within_root(p: &Pane) -> String {
    let root = tmux::sessions().into_iter().find(|s| s.name == p.session).map(|s| s.path).unwrap_or_default();
    if root.is_empty() || std::path::Path::new(&p.path).starts_with(&root) {
        p.path.clone()
    } else {
        root
    }
}

/// Build a window as sidebar plus one main pane, in that order.
///
/// The main pane is born at its final width. Creating it first and splitting a
/// sidebar off afterwards resizes it, and a shell redraws its prompt on every
/// resize, which is what left three stacked prompts on a fresh space.
/// `first` is the argv that creates the window itself (a session or a tab).
/// The argv for a new tab: detached, so it is built before it is ever shown.
///
/// A window created live is displayed while it is still being split, so the
/// shell draws its prompt and then has the rug pulled out from under it — and a
/// shell redraws on resize without clearing what it drew before, which is what
/// leaves a new tab with a smeared prompt. Detached, the window takes the
/// session's size (the attached client's) up front and nothing moves under the
/// shell. `space_new` has always done this; a tab is the same window. The
/// caller selects it once it is whole.
fn new_window_argv(session: &str, path: &str, name: &str) -> Vec<String> {
    ["new-window", "-d", "-a", "-t", &format!("{session}:"), "-c", path, "-n", name]
        .iter()
        .map(|s| s.to_string())
        .collect()
}

fn build_window(cfg: &Config, first: &[String], path: &str, cmd: Option<&str>, env: &[String])
    -> Result<(String, String), String>
{
    let sidebar = format!("{} _sidebar", shell_quote(&exe()));
    let mut args: Vec<String> = first.to_vec();
    args.extend(["-P".into(), "-F".into(), "#{window_id}\t#{pane_id}\t#{window_width}".into(), sidebar]);
    let out = tmux::run(&args)?;
    let f: Vec<&str> = out.split('\t').collect();
    let (wid, sid) = (f[0].to_string(), f[1].to_string());
    tmux::set_pane_opt(&sid, "@flokr_sidebar", "1");

    // Size the main pane so the sidebar lands on its configured width.
    let total: u16 = f.get(2).and_then(|w| w.parse().ok()).unwrap_or(200);
    let main_w = total.saturating_sub(cfg.sidebar_width + 1).max(20);
    let split = |width: Option<u16>| -> Result<String, String> {
        let mut args: Vec<String> = vec!["split-window".into(), "-h".into()];
        if let Some(w) = width {
            args.extend(["-l".into(), w.to_string()]);
        }
        args.extend([
            "-t".into(), sid.clone(), "-c".into(), path.into(),
            "-P".into(), "-F".into(), "#{pane_id}".into(),
        ]);
        for e in env {
            args.push("-e".into());
            args.push(e.clone());
        }
        // No command means a shell, and tmux picks it from default-command /
        // default-shell. Name it outright instead: a window whose only pane is
        // the sidebar is useless, and an empty default-command on a login shell
        // that exits at once is the one way to land there.
        args.push(match cmd {
            Some(c) => c.to_string(),
            None => login_shell(),
        });
        tmux::run(&args)
    };
    // A window narrower than the split asks for refuses the size outright;
    // take whatever tmux will give rather than leave the tab without a pane.
    let main = split(Some(main_w)).or_else(|_| split(None))?;

    // A shell born beside a pane that is still painting can leave a half-drawn
    // prompt behind. One detached redraw settles every new tab the same way an
    // attach does.
    let _ = tmux::run(&["run-shell", "-b", &format!("{} _tidy", shell_quote(&exe()))]);
    Ok((wid, main))
}

/// The interactive shell a plain pane should run, as a login shell, which is
/// what tmux itself would have started.
fn login_shell() -> String {
    format!("exec {} -l", shell_quote(&shell_path()))
}

/// The user's shell: `$SHELL`, else what tmux would have used, else `/bin/sh`.
pub fn shell_path() -> String {
    std::env::var("SHELL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| tmux::run(&["show-option", "-gqv", "default-shell"]).ok().filter(|s| !s.trim().is_empty()))
        .unwrap_or_else(|| "/bin/sh".into())
        .trim()
        .to_string()
}

pub fn shell_quote(s: &str) -> String {
    if s.chars().all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c)) {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

/// New window (tab) in the session of `target`, with its own sidebar.
/// `name` is the tab's label; without one it is the directory's name.
pub fn tab_new(cfg: &Config, target: Option<&str>, name: Option<&str>, path: Option<&str>)
    -> Result<String, String>
{
    let p = resolve_any(target)?;
    let session_path = tmux::sessions().into_iter().find(|s| s.name == p.session).map(|s| s.path).unwrap_or_default();
    let path = match path.map(str::trim).filter(|s| !s.is_empty()) {
        Some(x) => abs_path(x)?,
        None => if session_path.is_empty() { p.path.clone() } else { session_path },
    };
    let name = match name.map(str::trim).filter(|s| !s.is_empty()) {
        Some(n) => n.to_string(),
        None => basename(&path),
    };
    let first = new_window_argv(&p.session, &path, &name);
    let (wid, main) = build_window(cfg, &first, &path, None, &[])?;
    // Whole, then shown: the shell's prompt is drawn once, at its final size.
    let _ = tmux::run(&["select-window", "-t", &wid]);
    let _ = tmux::run(&["select-pane", "-t", &main]);
    Ok(wid)
}

/// Rename the tab `target` lives in. Tab names are the user's: `automatic-rename`
/// is off in the generated conf, so a name outlives whatever runs in the tab.
pub fn tab_rename(target: Option<&str>, name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("tab rename <name>".into());
    }
    let p = resolve_any(target)?;
    tmux::run(&["rename-window", "-t", &p.window_id, "--", name])?;
    Ok(name.to_string())
}

/// Close the tab `target` is in.
///
/// Closing a space's last tab ends the space, and the client moves on to the
/// space it was in last (`detach-on-destroy off` in the conf). Only the last
/// tab of the last space has nowhere to move on to: its end is the server's,
/// and flokr would be gone from the screen. That one is swapped for a fresh
/// tab in the same space rather than closed outright.
pub fn tab_close(cfg: &Config, target: Option<&str>) -> Result<(), String> {
    let p = resolve_any(target)?;
    let sessions = tmux::sessions();
    let only = sessions.len() == 1 && sessions[0].windows <= 1;
    if only {
        tab_new(cfg, Some(&p.pane_id), None, None)?;
    }
    tmux::run(&["kill-window", "-t", &p.window_id]).map(|_| ())
}

/// Move the tab `p` is in to the space `to`, agents, sidebar and all.
///
/// A tab you are looking at goes with you: the client switches over first, so
/// moving a space's last tab — which ends that space — never takes the client
/// down with it. A tab moved from somewhere else just leaves.
pub fn tab_move(p: &Pane, to: &str) -> Result<(), String> {
    if p.session == to {
        return Err("the tab is already in that space".into());
    }
    let here = tmux::run(&["display-message", "-p", "#{client_session}\t#{window_id}"]).unwrap_or_default();
    let follow = here.trim() == format!("{}\t{}", p.session, p.window_id);
    if follow {
        tmux::run(&["switch-client", "-t", &format!("{to}:")])?;
    }
    tmux::run(&["move-window", "-s", &p.window_id, "-t", &format!("{to}:")])?;
    if follow {
        tmux::run(&["select-window", "-t", &p.window_id])?;
    }
    Ok(())
}

// ── agents ───────────────────────────────────────────────────────────

pub fn agent_new(
    cfg: &Config,
    name: Option<&str>,
    kind: Option<&str>,
    target: Option<&str>,
    path: Option<&str>,
    tab: bool,
) -> Result<String, String> {
    let kind = kind.unwrap_or(&cfg.default_agent).to_string();
    let agent = cfg.agents.get(&kind).ok_or_else(|| {
        format!("unknown agent type '{kind}' (have: {})", cfg.agents.keys().cloned().collect::<Vec<_>>().join(", "))
    })?;
    let p = resolve_any(target)?;
    let path = match path {
        Some(x) => abs_path(x)?,
        None => within_root(&p),
    };
    let taken: Vec<String> = tmux::panes().into_iter().filter(|p| !p.name.is_empty()).map(|p| p.name).collect();
    let name = match name.map(str::trim).filter(|s| !s.is_empty()) {
        Some(n) => n.to_string(),
        None => {
            let base = basename(&path);
            (1..)
                .map(|i| if i == 1 { base.clone() } else { format!("{base}{i}") })
                .find(|c| !taken.contains(c))
                .unwrap_or(base)
        }
    };

    let env: Vec<String> = agent
        .env
        .iter()
        .map(|(k, v)| format!("{k}={}", config::expand_env(v)))
        .collect();
    if let Some(prog) = missing_program(&agent.cmd, &path, &env) {
        return Err(format!("{prog} not found: install it, or set default_agent in {}", config::dir().join("config.toml").display()));
    }

    // A fresh space or tab holds one idle shell. Take that pane over rather
    // than splitting beside it, which would leave a dead terminal behind.
    // Not when that shell is the one running this command, though: taking it
    // over kills this process mid-way, so `flokr swarm spawn -n 4` typed into
    // a fresh tab made one unnamed agent instead of four.
    let caller = tmux::inside().then(|| std::env::var("TMUX_PANE").ok()).flatten();
    let panes = tmux::panes();
    let idle_shell = (!tab)
        .then(|| {
            let mut in_win = panes.iter().filter(|x| x.window_id == p.window_id && !x.sidebar);
            let only = in_win.next().filter(|_| in_win.next().is_none())?;
            let ours = caller.as_deref() == Some(only.pane_id.as_str());
            (status::kind(only).is_none() && !ours).then(|| only.pane_id.clone())
        })
        .flatten();

    let pid = if let Some(pid) = idle_shell {
        let mut args: Vec<String> = vec![
            "respawn-pane".into(), "-k".into(), "-t".into(), pid.clone(), "-c".into(), path.clone(),
        ];
        for e in &env {
            args.push("-e".into());
            args.push(e.clone());
        }
        args.push(agent.cmd.clone());
        tmux::run(&args)?;
        pid
    } else if tab {
        let first = new_window_argv(&p.session, &path, &name);
        let (wid, pid) = build_window(cfg, &first, &path, Some(&agent.cmd), &env)?;
        let _ = tmux::run(&["select-window", "-t", &wid]);
        let _ = tmux::run(&["select-pane", "-t", &pid]);
        pid
    } else {
        let main = resolve_main(Some(&p.pane_id))?;
        let dir = if main.width >= 140 { "-h" } else { "-v" };
        let mut args: Vec<String> = vec![
            "split-window".into(), dir.into(), "-t".into(), main.pane_id.clone(),
            "-c".into(), path.clone(), "-P".into(), "-F".into(), "#{pane_id}".into(),
        ];
        for e in &env {
            args.push("-e".into());
            args.push(e.clone());
        }
        args.push(agent.cmd.clone());
        tmux::run(&args)?
    };
    tmux::set_pane_opt(&pid, "@flokr_name", &name);
    tmux::set_pane_opt(&pid, "@flokr_agent", &kind);
    return Ok(pid);
}

/// The program an agent's `cmd` starts, when it is plainly not installed.
///
/// A missing harness used to fail out of sight: tmux ran the command, it
/// exited at once, the pane closed and the window filled back in with a
/// shell, so `n` without Claude Code installed looked like nothing at all.
/// Only a plain first word is judged; anything with shell syntax in it is
/// left to the shell. It is missing only when no PATH the pane could get
/// finds it: the agent's own, the tmux server's, or flokr's.
fn missing_program(cmd: &str, dir: &str, env: &[String]) -> Option<String> {
    const BUILTINS: &[&str] =
        &["exec", "command", "builtin", "eval", "source", ".", "cd", "export", "time", "test", "[", ":", "true"];
    let prog = cmd.split_whitespace().next()?;
    if BUILTINS.contains(&prog) || !prog.chars().all(|c| c.is_ascii_alphanumeric() || "/._+-~".contains(c)) {
        return None;
    }
    let runnable = |p: &std::path::Path| {
        use std::os::unix::fs::PermissionsExt;
        p.metadata().map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)
    };
    if prog.contains('/') {
        let p = std::path::Path::new(dir).join(config::expand_tilde(prog));
        return (!runnable(&p)).then(|| prog.to_string());
    }
    let server = tmux::run(&["show-environment", "-g", "PATH"]).unwrap_or_default();
    let paths = env
        .iter()
        .filter_map(|e| e.strip_prefix("PATH=").map(str::to_string))
        .chain(server.trim().strip_prefix("PATH=").map(str::to_string))
        .chain(std::env::var("PATH").ok());
    let found = paths
        .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .any(|d| runnable(&d.join(prog)));
    (!found).then(|| prog.to_string())
}

/// Start or stop capturing an agent's output to a file.
///
/// tmux's own `pipe-pane`, the mechanism tmux-logging uses, pointed at a path
/// named for the agent rather than the pane, so a transcript is findable after
/// the pane is gone. `-o` makes tmux toggle, so a second call is a no-op rather
/// than a second copy of every line.
pub fn agent_log(p: &Pane, off: bool, quiet: bool) -> Result<(), String> {
    if off {
        tmux::run(&["pipe-pane", "-t", &p.pane_id])?;
        if !quiet { println!("logging off"); }
        return Ok(());
    }
    let dir = config::dir().join("logs");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let who = if p.name.is_empty() { p.pane_id.trim_start_matches('%') } else { &p.name };
    let file = dir.join(format!("{}-{stamp}.log", safe_name(who)));
    tmux::run(&["pipe-pane", "-o", "-t", &p.pane_id, &format!("cat >> {}", shell_quote(&file.to_string_lossy()))])?;
    if !quiet { println!("{}", file.display()); }
    Ok(())
}

/// A filename that survives an agent called `api/v2 (retry)`.
fn safe_name(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect()
}

/// Type text into an agent and press enter. The pause lets an agent's own TUI
/// take the line before the newline lands; without it fast agents drop input.
pub fn agent_send(p: &Pane, text: &str) -> Result<(), String> {
    tmux::run(&["send-keys", "-t", &p.pane_id, "-l", text])?;
    std::thread::sleep(Duration::from_millis(150));
    tmux::run(&["send-keys", "-t", &p.pane_id, "Enter"]).map(|_| ())
}

pub fn display_name(p: &Pane, sessions: &[tmux::Session]) -> String {
    let space = sessions
        .iter()
        .find(|s| s.name == p.session)
        .map_or_else(|| p.session.clone(), |s| s.label.clone());
    if !p.name.is_empty() {
        p.name.clone()
    } else if p.window_name != p.session && !p.window_name.is_empty() {
        format!("{space} · {}", p.window_name)
    } else {
        space
    }
}

/// All non-sidebar panes with kind and a status (no done/activity tracking — that lives in the sidebar).
pub fn agent_list() -> Vec<(Pane, String, Status)> {
    tmux::panes()
        .into_iter()
        .filter(|p| !p.sidebar)
        .map(|p| {
            let (kind, st) = match status::kind(&p) {
                Some(k) => {
                    let st = status::classify(&k, &tmux::screen(&p.pane_id), false);
                    // "done" is a held *idle* — work that ended out of sight.
                    // Without the idle test a stale flag outranks what the pane
                    // is actually doing, and an agent stopped dead on a prompt
                    // reports as finished to anything scripting against this.
                    let done = p.done && !p.viewed() && st == Status::Idle;
                    (k, if done { Status::Done } else { st })
                }
                None => ("shell".to_string(), Status::Shell),
            };
            (p, kind, st)
        })
        .collect()
}

pub fn find_agent(name: &str) -> Result<Pane, String> {
    let panes = tmux::panes();
    let sessions = tmux::sessions();
    panes
        .iter()
        .find(|p| p.pane_id == name)
        .or_else(|| panes.iter().find(|p| !p.sidebar && p.name == name))
        .or_else(|| panes.iter().find(|p| !p.sidebar && display_name(p, &sessions) == name))
        .or_else(|| {
            let tn = resolve_space(name).map(|s| s.name);
            panes.iter().find(|p| !p.sidebar && Some(&p.session) == tn.as_ref() && status::kind(p).is_some())
        })
        .cloned()
        .ok_or_else(|| format!("no agent '{name}'"))
}

/// The pane a command is about: -t, else $TMUX_PANE, else tmux's idea of current.
fn resolve_any(target: Option<&str>) -> Result<Pane, String> {
    let id = match target {
        Some(t) => t.to_string(),
        None => tmux::current_pane_id().ok_or("no current pane (is flokr running?)")?,
    };
    tmux::panes().into_iter().find(|p| p.pane_id == id).ok_or_else(|| format!("no pane {id}"))
}

/// Like resolve_any but never the sidebar: falls through to that window's main pane.
pub fn resolve_main(target: Option<&str>) -> Result<Pane, String> {
    let p = resolve_any(target)?;
    if !p.sidebar {
        return Ok(p);
    }
    let panes = tmux::panes();
    let mut in_win: Vec<&Pane> = panes.iter().filter(|x| x.window_id == p.window_id && !x.sidebar).collect();
    in_win.sort_by_key(|x| !x.pane_active);
    in_win.first().map(|x| (*x).clone()).ok_or("window has no main pane".into())
}

// ── dagr ─────────────────────────────────────────────────────────────

/// Split a pane running the DAG view beside the work it describes. The run
/// file is resolved in the pane's own directory, so `flokr dagr` in a project
/// finds that project's run.
fn dagr_pane(target: Option<&str>, arg: Option<&str>) -> Result<(), String> {
    let p = resolve_main(target)?;
    let path = crate::dagr::find(arg, std::path::Path::new(&p.path))?;
    // Already open beside us? Focus it rather than stacking a second copy.
    if let Some(open) = tmux::panes().into_iter().find(|x| x.window_id == p.window_id && x.dagr) {
        return tmux::run(&["select-pane", "-t", &open.pane_id]).map(|_| ());
    }
    let dir = if p.width >= 150 { "-h" } else { "-v" };
    let cmd = format!("{} _dagr {}", shell_quote(&exe()), shell_quote(&path.to_string_lossy()));
    let id = tmux::run(&[
        "split-window", dir, "-t", &p.pane_id, "-c", &p.path, "-P", "-F", "#{pane_id}", &cmd,
    ])?;
    tmux::set_pane_opt(&id, "@flokr_dagr", "1");
    tmux::set_pane_opt(&id, "@flokr_tidied", "1");
    Ok(())
}

/// The sidebar's `d`: open dagr on the tab's main pane.
pub fn dagr_open(window_id: &str) -> Result<(), String> {
    let main = tmux::panes()
        .into_iter()
        .filter(|x| x.window_id == window_id && !x.sidebar && !x.dagr)
        .max_by_key(|x| x.pane_active)
        .ok_or("this tab has no main pane")?;
    dagr_pane(Some(&main.pane_id), None)
}

/// Open the bottom bar for a picker, sized to the list it is about to hold.
///
/// The height cannot live in the key binding. tmux has no idea how many spaces
/// there are, so the binding had to name a number, and ten rows for a list of
/// one is the slab of empty bar this exists to get rid of — a picker should be
/// the same three rows renaming a tab is when it has as much to say. So the
/// binding calls flokr, flokr counts, and flokr opens the popup itself.
pub fn pick_popup(cfg: &Config, what: &str, target: Option<&str>) -> Result<(), String> {
    let rows = crate::pick::rows(cfg, what);
    if what == "move" && rows == 0 {
        return Err("no other space to move this tab to".into());
    }
    // A list row each, then the line you type on and the hint under it.
    let h = rows.clamp(1, crate::pick::MAX_ROWS) + 2;
    // `move` is the one picker that acts on a tab, so it carries which one.
    let cmd = match (what, target) {
        ("move", Some(t)) => format!("{} -q tab move -t {t}", exe_quoted()),
        _ => format!("{} -q {what}", exe_quoted()),
    };
    let mut args: Vec<String> =
        ["display-popup", "-B", "-w", "100%", "-h", &h.to_string(), "-x", "0", "-y", "#{client_height}", "-E", &cmd]
            .iter()
            .map(|s| s.to_string())
            .collect();
    // The sidebar calls this from inside a pane and has a client already; a key
    // binding's `run-shell` has none, and `display-popup` refuses without one.
    let session = target.and_then(|t| resolve_any(Some(t)).ok()).map(|p| p.session);
    if let Some(c) = tmux::client_for(session.as_deref()) {
        args.splice(1..1, ["-c".to_string(), c]);
    }
    tmux::run(&args).map(|_| ())
}

/// Shut or reopen the sidebar of this tab, from the mark in the bar above it.
///
/// The sidebar owns the state — it resizes itself, redraws at its new width and
/// records which way it is — so the click presses the key it would have pressed
/// rather than setting anything itself. One source of truth, and no second
/// place to keep the width in step.
fn toggle_side(target: Option<&str>) -> Result<(), String> {
    let p = resolve_any(target)?;
    let side = tmux::panes()
        .into_iter()
        .find(|x| x.window_id == p.window_id && x.sidebar)
        .ok_or("no sidebar in this tab")?;
    let shut = tmux::run(&["display-message", "-p", "-t", &side.pane_id, "#{@flokr_collapsed}"])
        .map(|s| s.trim() == "1")
        .unwrap_or(false);
    let key = if shut { ">" } else { "<" };
    tmux::run(&["send-keys", "-l", "-t", &side.pane_id, key]).map(|_| ())
}

fn focus(target: Option<&str>) -> Result<(), String> {
    let p = resolve_any(target)?;
    if p.sidebar {
        return tmux::run(&["last-pane", "-t", &p.window_id]).map(|_| ());
    }
    let side = tmux::panes().into_iter().find(|x| x.window_id == p.window_id && x.sidebar).ok_or("no sidebar in this tab")?;
    tmux::run(&["select-pane", "-t", &side.pane_id]).map(|_| ())
}

// ── the bottom prompt bar ────────────────────────────────────────────

/// Read one line in the popup the `_ask` bindings open along the bottom of the
/// screen, vim's `:` line rather than tmux's, which can only ever sit on the
/// status bar — and flokr's status bar is pinned to the top.
///
/// A plain raw-mode reader: tmux has already sized the popup to one row, so
/// there is nothing to lay out and no need for a terminal backend. Returns
/// `None` when the prompt was cancelled.
fn ask_line(title: &str, hint: &str, initial: &str) -> Result<Option<String>, String> {
    use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
    use ratatui::prelude::*;
    use ratatui::widgets::Paragraph;

    let mut term = ratatui::init();
    let mut buf = initial.to_string();
    // A bar, not a hole in the screen. `bar` is colour 0 — the darkest slot in
    // the terminal's own theme — and `bar_text` its foreground, the cream that
    // sits on that same near-black in every other window. Painting with Reset
    // instead left the pane's own text showing between the rows, which is what
    // stopped this reading as a command line at all.
    let t = &config::load().unwrap_or_default().theme;
    let (bg, fg) = (config::color(t.bar_bg()), config::color(&t.bar_text));
    let ground = Style::default().bg(bg).fg(fg);
    let bright = ground;
    let faint = ground.fg(config::color(&t.dim));

    let out = loop {
        if let Err(e) = term.draw(|f| {
            let area = f.area();
            // Paint every cell first: a popup opens over a pane, and any cell
            // left untouched shows that pane through the bar.
            f.render_widget(Paragraph::new("").style(ground), area);
            let [head, line, foot] = Layout::vertical([
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Min(0),
            ])
            .areas(area);

            f.render_widget(
                Paragraph::new(Line::from(Span::styled(format!("  {title}"), bright.add_modifier(Modifier::BOLD)))).style(ground),
                head,
            );
            // A shell's own prompt shape, so typing here feels like typing
            // anywhere else in the terminal.
            f.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled("  ❯ ", bright.add_modifier(Modifier::BOLD)),
                    Span::styled(buf.clone(), bright),
                    Span::styled("█", faint),
                ]))
                .style(ground),
                line,
            );
            f.render_widget(
                Paragraph::new(Line::from(Span::styled(format!("  {hint}"), faint))).style(ground),
                foot,
            );
        }) {
            break Err(e.to_string());
        }

        match event::read() {
            Ok(Event::Key(k)) if k.kind != KeyEventKind::Release => {
                let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
                match k.code {
                    KeyCode::Enter => break Ok(Some(buf.clone())),
                    KeyCode::Esc => break Ok(None),
                    KeyCode::Char('c' | 'g') if ctrl => break Ok(None),
                    KeyCode::Char('u') if ctrl => buf.clear(),
                    KeyCode::Char('w') if ctrl => {
                        let cut = buf.trim_end();
                        buf.truncate(cut.rfind(' ').map(|i| i + 1).unwrap_or(0));
                    }
                    KeyCode::Backspace => { buf.pop(); }
                    KeyCode::Char(c) => buf.push(c),
                    _ => {}
                }
            }
            Ok(_) => {}
            Err(e) => break Err(e.to_string()),
        }
    };

    ratatui::restore();
    out.map(|o| o.filter(|s| !s.trim().is_empty()))
}

/// `name path`, `name`, or a path on its own — whichever was typed.
///
/// A line that is already a directory is one field and not two: paths carry
/// spaces far more often than names do, and splitting on whitespace turned
/// `~/my code/api` into a space called `~/my` on a path called `code/api`,
/// which failed with the popup already closing over the error. A path alone
/// takes its directory's name, exactly as `space new` with no name does.
/// `name [path]`, typed as one line, into its two halves.
///
/// A space in a name is not a path: "flokr 2" is a tab called flokr 2, not a
/// tab called flokr in a folder called 2 — which is what splitting on the
/// first space made of it, and it failed with "no such file or directory".
/// The last word is a path only when it reads as one: it names a directory
/// that exists, or it has a slash, a `~` or a leading dot. Everything before
/// it is the name, spaces and all. A line that is a directory on its own
/// takes that folder's name.
pub fn split_name_line(v: &str) -> (String, Option<String>) {
    let line = v.trim();
    let full = config::expand_tilde(line);
    if !line.is_empty() && std::path::Path::new(&full).is_dir() {
        return (basename(&full), Some(line.to_string()));
    }
    if let Some((name, last)) = line.rsplit_once(char::is_whitespace) {
        let name = name.trim();
        if !name.is_empty() && looks_like_path(last) {
            return (name.to_string(), Some(last.to_string()));
        }
    }
    (line.to_string(), None)
}

fn looks_like_path(w: &str) -> bool {
    w.contains('/')
        || w.starts_with('~')
        || w.starts_with('.')
        || std::path::Path::new(&config::expand_tilde(w)).is_dir()
}

/// `name [type]` for an agent: the last word is a type only if it is one.
pub fn split_agent_line(cfg: &Config, v: &str) -> (String, Option<String>) {
    let line = v.trim();
    if let Some((name, last)) = line.rsplit_once(char::is_whitespace) {
        if cfg.agents.contains_key(last) && !name.trim().is_empty() {
            return (name.trim().to_string(), Some(last.to_string()));
        }
    }
    (line.to_string(), None)
}

/// The `_ask` subcommand: prompt along the bottom, then do the thing. Each arm
/// owns its prefill, so the binding stays a bare `flokr _ask <what>`.
fn ask(what: &str, extra: &[String]) -> Result<(), String> {
    match what {
        // No -t: tmux does not expand #{} formats in a popup's command, so the
        // binding cannot hand us a pane id. The popup shares the client, so
        // tmux's own current window is already the tab the key was pressed on.
        "rename" => {
            let now = tmux::run(&["display-message", "-p", "#W"])?;
            if let Some(name) = ask_line("rename tab", "enter  rename    esc  cancel", now.trim())? {
                tmux::run(&["rename-window", "--", name.trim()])?;
            }
            Ok(())
        }
        "tab" => {
            let cfg = ensure_setup()?;
            let Some(v) = ask_line("new tab", "name [path]    esc  cancel", "")? else { return Ok(()) };
            let (name, path) = split_name_line(&v);
            tab_new(&cfg, None, Some(&name), path.as_deref())?;
            Ok(())
        }
        "space" => {
            let cfg = ensure_setup()?;
            let hint = "name [path]  ·  a path on its own takes its own name  ·  no path: set its root later    esc  cancel";
            let Some(v) = ask_line("new space", hint, "")? else { return Ok(()) };
            let (label, path) = split_name_line(&v);
            let name = space_new(&cfg, &label, path.as_deref())?;
            // Go there. A space you cannot see is the same as one that was
            // never made, which is what made this look broken.
            tmux::run(&["switch-client", "-t", &format!("{name}:")])?;
            Ok(())
        }
        // The space comes in as an argument: the sidebar asks about the space
        // under its selection, which need not be the one the popup is in.
        "root" => {
            let s = match extra.first() {
                Some(n) => tmux::sessions().into_iter().find(|s| &s.name == n).ok_or_else(|| format!("no space {n}"))?,
                None => space_of(None)?,
            };
            let hint = "where this space's tabs open  ·  empty clears it    esc  cancel";
            // Prefilled with a trailing slash, so typing on from `~` makes
            // `~/Downloads/x` and not `~Downloads/x`, which names no directory.
            let mut now = crate::pick::tilde(&s.path);
            if !now.is_empty() && !now.ends_with('/') {
                now.push('/');
            }
            let Some(v) = ask_line(&format!("root of {}", s.label), hint, &now)? else { return Ok(()) };
            space_root(&s.name, Some(&v))
        }
        "agent" | "agent-tab" => {
            let cfg = ensure_setup()?;
            let tab = what == "agent-tab";
            let title = if tab { "new agent in a new tab" } else { "new agent" };
            let kinds = cfg.agents.keys().cloned().collect::<Vec<_>>().join(" ");
            let hint = format!("name [type]    types: {kinds}    esc  cancel");
            let Some(v) = ask_line(title, &hint, "")? else { return Ok(()) };
            let (name, kind) = split_agent_line(&cfg, &v);
            let id = agent_new(&cfg, Some(&name), kind.as_deref(), None, None, tab)?;
            let _ = tmux::run(&["select-pane", "-t", &id]);
            Ok(())
        }
        // Fan a prompt out from the same bar: to the panes named after it,
        // when a sidebar's card asked, or to this tab's agents otherwise.
        //
        // The card's form is `swarm <sidebar pane> <member pane>…`. The
        // popup cannot tell its sidebar what happened, so the bar marks the
        // sidebar's pane with `@flokr_fired` when the prompt actually went
        // out, and the sidebar lights its card off that and clears it.
        "swarm" if !extra.is_empty() => {
            let (from, ids) = extra.split_first().expect("a sidebar pane");
            let panes: Vec<Pane> = tmux::panes().into_iter().filter(|p| ids.contains(&p.pane_id)).collect();
            let n = panes.len();
            if n == 0 {
                return Err("the swarm is gone".into());
            }
            let hint = format!("goes to all {n} agents in the swarm    esc  cancel");
            let Some(text) = ask_line("prompt the swarm", &hint, "")? else { return Ok(()) };
            let mut sent = 0;
            for p in &panes {
                match agent_send(p, &text) {
                    Ok(()) => sent += 1,
                    Err(e) => eprintln!("flokr: {}: {e}", p.pane_id),
                }
            }
            if sent > 0 {
                tmux::set_pane_opt(from, "@flokr_fired", "1");
            }
            let _ = tmux::run(&["display-message", &format!("flokr: sent to {sent} agents")]);
            Ok(())
        }
        "swarm" => {
            let sel = crate::swarm::Sel::default();
            let n = crate::swarm::select(&sel)?.len();
            let hint = format!("goes to all {n} agents in this tab    esc  cancel");
            let Some(text) = ask_line("prompt the swarm", &hint, "")? else { return Ok(()) };
            crate::swarm::send(&sel, &text, true)?;
            let _ = tmux::run(&["display-message", &format!("flokr: sent to {n} agents")]);
            Ok(())
        }
        _ => Err(format!("unknown prompt '{what}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_with_a_space_is_one_name() {
        assert_eq!(split_name_line("flokr 2"), ("flokr 2".into(), None));
        assert_eq!(split_name_line("  my big project  "), ("my big project".into(), None));
        assert_eq!(split_name_line("flokr"), ("flokr".into(), None));
        assert_eq!(split_name_line(""), ("".into(), None));
    }

    #[test]
    fn a_last_word_that_reads_as_a_path_is_one() {
        assert_eq!(split_name_line("flokr 2 ~/src/flokr"), ("flokr 2".into(), Some("~/src/flokr".into())));
        assert_eq!(split_name_line("notes ./docs"), ("notes".into(), Some("./docs".into())));
        assert_eq!(split_name_line("tmp /tmp"), ("tmp".into(), Some("/tmp".into())));
        // A folder that exists is a path even without a slash: cwd is the crate root here.
        assert_eq!(split_name_line("code src"), ("code".into(), Some("src".into())));
    }

    #[test]
    fn a_bare_directory_takes_its_own_name() {
        assert_eq!(split_name_line("/tmp"), ("tmp".into(), Some("/tmp".into())));
    }

    /// Everything the bar draws over the sidebar is as wide as the pane under
    /// it, so the divider that follows lands on the pane edge — open or shut.
    fn plain(fmt: &str) -> String {
        let mut out = String::new();
        let mut rest = fmt;
        while let Some(i) = rest.find("#[") {
            out.push_str(&rest[..i]);
            rest = match rest[i..].find(']') {
                Some(j) => &rest[i + j + 1..],
                None => "",
            };
        }
        out.push_str(rest);
        out
    }

    #[test]
    fn the_bar_over_the_sidebar_is_the_sidebars_width() {
        let cfg = Config::default();
        let w = cfg.sidebar_width as usize;
        assert_eq!(plain(&side_open(&cfg)).chars().count(), w, "{:?}", plain(&side_open(&cfg)));
        assert_eq!(plain(&side_shut(&cfg.theme)).chars().count(), crate::sidebar::COLLAPSED_W as usize);
    }

    #[test]
    fn the_header_ends_on_the_mark_that_shuts_it() {
        let open = plain(&side_open(&Config::default()));
        assert!(open.starts_with(" \u{28bc}\u{280d} spaces"), "{open:?}");
        assert!(open.ends_with(" \u{ab} "), "{open:?}");
    }

    #[test]
    fn a_harness_that_is_not_installed_says_so() {
        let none: &[String] = &[];
        assert_eq!(missing_program("flokr-no-such-harness --yolo", "/", none).as_deref(), Some("flokr-no-such-harness"));
        assert_eq!(missing_program("/nowhere/harness", "/", none).as_deref(), Some("/nowhere/harness"));
        assert_eq!(missing_program("sh -c 'echo hi'", "/", none), None);
        assert_eq!(missing_program("/bin/sh", "/", none), None);
        // An agent's own PATH counts: that is the one its pane starts with.
        let dir = std::env::temp_dir().join(format!("flokr-path-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bin = dir.join("flokr-private-harness");
        std::fs::write(&bin, "#!/bin/sh\n").unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let env = vec![format!("PATH={}", dir.display())];
        assert_eq!(missing_program("flokr-private-harness", "/", &env), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shell_syntax_is_left_to_the_shell() {
        let none: &[String] = &[];
        for cmd in ["FOO=1 claude", "exec claude", "$HOME/bin/claude", "(cd x && claude)", ""] {
            assert_eq!(missing_program(cmd, "/", none), None, "{cmd:?}");
        }
    }
}
