//! Commands. The sidebar calls the same functions, so there is one code path.

use crate::config::{self, Config};
use crate::status::{self, Status};
use crate::tmux::{self, Pane};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

pub const HELP: &str = "\
flokr — ultra-minimal agent command center on tmux

  flokr [space]                      open (creates spaces from config on first run)
  flokr space new [name] [path]      new space (no name: this directory)
  flokr space ls | rm <name>
  flokr tab new [path]               new project tab in the current space
  flokr agent new [name] [-a type] [-c path] [--tab]
  flokr agent ls                     name  kind  status  space  tab  pane
  flokr agent wait <name> [--timeout secs]   block until not working
  flokr agent send <name> <text…>    type into an agent and press enter
  flokr agent read <name> [-n lines]
  flokr agent kill <name>
  flokr split -h|-v                  plain shell pane
  flokr focus                        toggle sidebar / main pane
  flokr config [reset]               show paths (reset rewrites tmux.conf)

  agent types come from ~/.config/flokr/config.toml (claude, deepseek, hamr, …)
  creating never prompts; the capital key is the one that asks for a name
  in the TUI: prefix ctrl+b, then  n agent · N agent in tab · t tab · S space · q detach · ? keys
";

pub struct Args {
    pub pos: Vec<String>,
    pub opts: HashMap<String, String>,
    pub flags: HashSet<String>,
}

pub fn parse(argv: Vec<String>) -> Args {
    let mut a = Args { pos: vec![], opts: HashMap::new(), flags: HashSet::new() };
    let value_opts = ["-t", "-a", "-c", "-n", "--timeout"];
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
    let a = parse(argv);
    let cmd = a.pos.first().map(String::as_str).unwrap_or("open");
    let sub = a.pos.get(1).map(String::as_str).unwrap_or("");
    let rest: Vec<String> = a.pos.iter().skip(2).cloned().collect();
    match cmd {
        "help" | "-h" | "--help" => { print!("{HELP}"); Ok(()) }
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
        "_sidebar" => { let cfg = ensure_setup()?; crate::sidebar::run(cfg) }
        "config" => config_cmd(sub),
        "open" => open(if sub.is_empty() { None } else { Some(sub) }),
        "space" => {
            let cfg = ensure_setup()?;
            match sub {
                "new" => {
                    let words: Vec<String> = rest.iter().flat_map(|s| s.split_whitespace().map(String::from)).collect();
                    let s = match words.first() {
                        Some(name) => space_new(&cfg, name, words.get(1).map(String::as_str))?,
                        None => space_here(&cfg, a.opts.get("-t").map(String::as_str))?,
                    };
                    println!("{s}");
                    Ok(())
                }
                "ls" | "" => {
                    for s in tmux::sessions() {
                        let br = status::git_branch(&s.path).unwrap_or_default();
                        println!("{}\t{}\t{}\t{}", s.label, s.path, br, if s.attached { "attached" } else { "" });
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
                    let w = tab_new(&cfg, a.opts.get("-t").map(String::as_str), rest.first().map(String::as_str))?;
                    println!("{w}");
                    Ok(())
                }
                _ => Err(format!("unknown: tab {sub}")),
            }
        }
        "agent" => {
            let cfg = ensure_setup()?;
            match sub {
                "new" => {
                    // `name [type]` may arrive as one string from tmux command-prompt.
                    let words: Vec<String> = rest.iter().flat_map(|s| s.split_whitespace().map(String::from)).collect();
                    let name = words.first().cloned();
                    let kind = a.opts.get("-a").cloned().or_else(|| words.get(1).cloned());
                    let id = agent_new(
                        &cfg,
                        name.as_deref(),
                        kind.as_deref(),
                        a.opts.get("-t").map(String::as_str),
                        a.opts.get("-c").map(String::as_str),
                        a.flags.contains("--tab"),
                    )?;
                    println!("{id}");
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
                    let text = rest[1..].join(" ");
                    tmux::run(&["send-keys", "-t", &p.pane_id, "-l", &text])?;
                    std::thread::sleep(Duration::from_millis(150));
                    tmux::run(&["send-keys", "-t", &p.pane_id, "Enter"]).map(|_| ())
                }
                "read" => {
                    let name = rest.first().ok_or("agent read <name>")?;
                    let p = find_agent(name)?;
                    let n = a.opts.get("-n").cloned().unwrap_or_else(|| "40".into());
                    println!("{}", tmux::run(&["capture-pane", "-p", "-t", &p.pane_id, "-S", &format!("-{n}")])?);
                    Ok(())
                }
                "kill" => {
                    let name = rest.first().ok_or("agent kill <name>")?;
                    let p = find_agent(name)?;
                    tmux::run(&["kill-pane", "-t", &p.pane_id]).map(|_| ())
                }
                _ => Err(format!("unknown: agent {sub}")),
            }
        }
        "split" => {
            ensure_setup()?;
            let p = resolve_main(a.opts.get("-t").map(String::as_str))?;
            let dir = if a.flags.contains("-v") { "-v" } else { "-h" };
            tmux::run(&["split-window", dir, "-t", &p.pane_id, "-c", &p.path]).map(|_| ())
        }
        "focus" => {
            ensure_setup()?;
            focus(a.opts.get("-t").map(String::as_str))
        }
        other => Err(format!("unknown command: {other}\n{HELP}")),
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
    let conf_ok = std::fs::read_to_string(tmux::conf_path())
        .ok()
        .and_then(|t| t.lines().find_map(|l| l.strip_prefix("# flokr-exe: ").map(String::from)))
        .map(|p| std::path::Path::new(&p).exists())
        .unwrap_or(false);
    if !conf_ok {
        write_tmux_conf(&cfg)?;
    }
    Ok(cfg)
}

fn exe() -> String {
    std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| "flokr".into())
}

/// One lockup row as tmux format spans: a colour per cell, so the diagonal
/// gradient runs across the whole piece the way hamr's lockup does.
pub fn logo_row(t: &config::Theme, y: usize, shine: Option<&config::Shine>) -> String {
    config::lockup(y)
        .chars()
        .enumerate()
        .map(|(x, c)| {
            if c == ' ' || c == '\u{2800}' {
                " ".to_string()
            } else {
                format!("#[fg={}]#[bg={}]{c}", config::logo_color(t, x, y, shine), t.panel_bg())
            }
        })
        .collect()
}

/// The three rows of the tab strip. Each tab is an outlined box spanning the
/// whole bar, so the name needs a fixed width for the borders to line up.
/// No top-level comma may appear inside `#{W:a,b}`, hence one attribute per `#[]`.
fn tab_rows(cfg: &Config) -> [String; 3] {
    let t = &cfg.theme;
    let n = cfg.tab_width.max(4) as usize;
    const H: char = '\u{2500}';
    const V: char = '\u{2502}';
    let bar: String = std::iter::repeat(H).take(n + 2).collect();
    let name = format!("#{{p{n}:#{{={n}:#{{window_name}}}}}}");
    let range = "#[range=window|#{window_index}]";
    let bg = t.panel_bg();

    let edge = |c: &str, l: char, r: char| format!("{range}#[fg={c}]#[bg={bg}]{l}{bar}{r}#[norange] ");
    let top = |c: &str| edge(c, '\u{250c}', '\u{2510}');
    let bottom = |c: &str| edge(c, '\u{2514}', '\u{2518}');
    let mid = |c: &str, fg: &str, em: (&str, &str)| {
        format!(
            "{range}#[fg={c}]#[bg={bg}]{V}#[fg={fg}]{} {name} #[fg={c}]{}{V}#[norange] ",
            em.0, em.1
        )
    };

    let plain = ("", "");
    let strong = ("#[bold]#[italics]", "#[noitalics]#[nobold]");
    [
        format!("#{{W:{},{}}}", top(&t.faint), top(&t.border)),
        format!(
            "#{{W:{},{}}}",
            mid(&t.faint, &t.dim, plain),
            mid(&t.border, &t.accent, strong)
        ),
        format!("#{{W:{},{}}}", bottom(&t.faint), bottom(&t.border)),
    ]
}

/// A clickable button on the bar, unboxed so it stays quiet beside the tabs.
fn button(t: &config::Theme, name: &str, glyph: &str) -> String {
    format!("#[range=user|{name}]#[fg={}]#[bg={}] {glyph} #[norange]", t.dim, t.panel_bg())
}

fn write_tmux_conf(cfg: &Config) -> Result<(), String> {
    let t = &cfg.theme;
    // The tab strip starts past whichever is wider, the sidebar or the lockup.
    let left = (cfg.sidebar_width as usize).max(config::lockup_width());
    let tabs = tab_rows(cfg);
    let nav = format!("{}{}", button(t, "prevtab", "\u{2039}"), button(t, "nexttab", "\u{203a}"));
    let add = format!("{}{}", button(t, "addtab", "+"), button(t, "deltab", "\u{2212}"));
    let text = format!("# flokr-exe: {}\n{}", exe(), include_str!("flokr.tmux.conf"))
        .replace("{{TABS0}}", &tabs[0])
        .replace("{{TABS1}}", &tabs[1])
        .replace("{{TABS2}}", &tabs[2])
        .replace("{{NAV}}", &nav)
        .replace("{{ADD}}", &add)
        .replace("{{EXE}}", &exe())
        .replace("{{CONF}}", &tmux::conf_path().to_string_lossy())
        .replace("{{LOGO0}}", "#{@flokr_logo0}")
        .replace("{{LOGO1}}", "#{@flokr_logo1}")
        .replace("{{LOGO2}}", "#{@flokr_logo2}")
        .replace("{{RULE}}", &"\u{2500}".repeat(500))
        .replace("{{PAD}}", &" ".repeat(left - config::lockup_width() + 1))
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
        .replace("{{ACCENT}}", &t.accent);
    std::fs::write(tmux::conf_path(), text).map_err(|e| e.to_string())
}

/// Paint the lockup into the `@flokr_logo*` options the status bar reads. One
/// tmux call sets all three rows, so a frame costs a single round trip.
pub fn paint_logo(t: &config::Theme, shine: Option<&config::Shine>) {
    let rows: Vec<String> = (0..config::lockup_rows()).map(|y| logo_row(t, y, shine)).collect();
    let mut args: Vec<String> = vec![];
    for (y, row) in rows.iter().enumerate() {
        if y > 0 {
            args.push(";".into());
        }
        args.extend(["set-option".into(), "-g".into(), format!("@flokr_logo{y}"), row.clone()]);
    }
    let _ = tmux::run(&args);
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
    let cfg = ensure_setup()?;
    let mut sessions = tmux::sessions();
    if sessions.is_empty() {
        if cfg.spaces.is_empty() {
            let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
            let name = basename(&cwd.to_string_lossy());
            space_new(&cfg, &name, Some(&cwd.to_string_lossy()))?;
        } else {
            for s in &cfg.spaces {
                space_new(&cfg, &s.name, Some(&s.path))?;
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
    let label = label.trim().to_string();
    let name = tmux_name(&label);
    if name.is_empty() {
        return Err("space needs a name".into());
    }
    if let Some(s) = resolve_space(&label) {
        return Ok(s.name);
    }
    let path = match path {
        Some(p) => abs_path(p)?,
        None => std::env::current_dir().map_err(|e| e.to_string())?.to_string_lossy().into_owned(),
    };
    // Build at the size the window will actually be, so nothing has to resize
    // later: an attached client's size if there is one, otherwise this
    // terminal's, since the client about to attach is almost always this one.
    let (w, h) = tmux::client_size()
        .or_else(|| crossterm::terminal::size().ok().filter(|(w, _)| *w > 1))
        .unwrap_or((220, 60));
    let first: Vec<String> = [
        "new-session", "-d", "-s", &name, "-c", &path, "-n", &basename(&path),
        "-x", &w.to_string(), "-y", &h.to_string(),
    ].iter().map(|s| s.to_string()).collect();
    build_window(cfg, &first, &path, None, &[])?;
    tmux::run(&["set-option", "-t", &format!("{name}:"), "@flokr_path", &path])?;
    tmux::run(&["set-option", "-t", &format!("{name}:"), "@flokr_label", &label])?;
    paint_logo(&cfg.theme, None);
    Ok(name)
}

/// Build a window as sidebar plus one main pane, in that order.
///
/// The main pane is born at its final width. Creating it first and splitting a
/// sidebar off afterwards resizes it, and a shell redraws its prompt on every
/// resize, which is what left three stacked prompts on a fresh space.
/// `first` is the argv that creates the window itself (a session or a tab).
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
    let mut args: Vec<String> = vec![
        "split-window".into(), "-h".into(), "-l".into(), main_w.to_string(),
        "-t".into(), sid.clone(), "-c".into(), path.into(),
        "-P".into(), "-F".into(), "#{pane_id}".into(),
    ];
    for e in env {
        args.push("-e".into());
        args.push(e.clone());
    }
    if let Some(c) = cmd {
        args.push(c.to_string());
    }
    let main = tmux::run(&args)?;
    Ok((wid, main))
}

fn shell_quote(s: &str) -> String {
    if s.chars().all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c)) {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

/// New window (tab) in the session of `target`, with its own sidebar.
pub fn tab_new(cfg: &Config, target: Option<&str>, path: Option<&str>) -> Result<String, String> {
    let p = resolve_any(target)?;
    let session_path = tmux::sessions().into_iter().find(|s| s.name == p.session).map(|s| s.path).unwrap_or_default();
    let path = match path.map(str::trim).filter(|s| !s.is_empty()) {
        Some(x) => abs_path(x)?,
        None => if session_path.is_empty() { p.path.clone() } else { session_path },
    };
    let first: Vec<String> = [
        "new-window", "-a", "-t", &format!("{}:", p.session), "-c", &path, "-n", &basename(&path),
    ].iter().map(|s| s.to_string()).collect();
    let (wid, _) = build_window(cfg, &first, &path, None, &[])?;
    Ok(wid)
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
        None => p.path.clone(),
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

    // A fresh space or tab holds one idle shell. Take that pane over rather
    // than splitting beside it, which would leave a dead terminal behind.
    let panes = tmux::panes();
    let idle_shell = (!tab)
        .then(|| {
            let mut in_win = panes.iter().filter(|x| x.window_id == p.window_id && !x.sidebar);
            let only = in_win.next().filter(|_| in_win.next().is_none())?;
            status::kind(only).is_none().then(|| only.pane_id.clone())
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
        let first: Vec<String> = ["new-window", "-a", "-t", &format!("{}:", p.session), "-n", &name]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let (_, pid) = build_window(cfg, &first, &path, Some(&agent.cmd), &env)?;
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
                    (k, if p.done && !p.viewed() { Status::Done } else { st })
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

fn focus(target: Option<&str>) -> Result<(), String> {
    let p = resolve_any(target)?;
    if p.sidebar {
        return tmux::run(&["last-pane", "-t", &p.window_id]).map(|_| ());
    }
    let side = tmux::panes().into_iter().find(|x| x.window_id == p.window_id && x.sidebar).ok_or("no sidebar in this tab")?;
    tmux::run(&["select-pane", "-t", &side.pane_id]).map(|_| ())
}
