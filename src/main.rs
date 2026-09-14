mod cli;
mod config;
mod dagr;
mod icons;
mod sidebar;
mod status;
mod tmux;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = cli::run(args) {
        eprintln!("flokr: {e}");
        std::process::exit(1);
    }
}
