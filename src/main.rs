mod cli;
mod config;
mod cpu;
mod dagr;
mod graph;
mod icons;
mod notify;
mod sidebar;
mod status;
mod pick;
mod snapshot;
mod swarm;
mod tmux;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = cli::run(args) {
        eprintln!("flokr: {e}");
        std::process::exit(1);
    }
}
