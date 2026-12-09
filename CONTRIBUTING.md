# Working on flokr

```sh
git clone https://github.com/stackedlol/flokr && cd flokr
cargo test
./scripts/reload
```

`./scripts/reload` is the one command to run after an edit. A plain `cargo build`
refreshes none of the three copies of flokr that are live at once: the binary on
`PATH`, a generated tmux.conf whose every binding names that binary by absolute
path, and the sidebar panes, each one still running the build it started from.
`reload` installs, regenerates the conf into the running server and respawns
every sidebar, so what you changed is what you are using.

`cargo test` runs the suite. CI runs it on macOS and on Linux, x86_64 and arm64.

## The README's pictures

`docs/assets/banner.png`, `docs/assets/social.png` and the frames around the
GIFs come from `scripts/demo/brand.py`. It reads the mark straight out of
`src/hello.rs`, so they follow the logo when it changes. It needs Python 3 and
Google Chrome, which it runs headless; set `CHROME` if Chrome is not in
`/Applications`.

```sh
python3 scripts/demo/brand.py
```

The GIFs are [VHS](https://github.com/charmbracelet/vhs) tapes. They play
against a throwaway `HOME` and tmux server, with stand-in agents
(`scripts/demo/agent`) that call no model and act out a fixed script, so every
take tells the same story and nothing from your own machine shows up. Rebuild
that world before each take, because the stand-ins count from the first agent
started:

```sh
brew install vhs && brew install --cask font-fira-code
cargo build --release
scripts/demo/setup.sh && vhs scripts/demo/hero.tape
scripts/demo/setup.sh && vhs scripts/demo/swarm.tape
```
