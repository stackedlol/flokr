<p align="center">
  <img src="docs/assets/banner.png" alt="flokr. Every agent. One glance." width="880">
</p>

<p align="center">
  A sidebar for your coding agents, on tmux.<br>
  Who is working, who is done, and who needs you.
</p>

<p align="center">
  <a href="https://github.com/stackedlol/flokr/actions/workflows/ci.yml"><img src="https://github.com/stackedlol/flokr/actions/workflows/ci.yml/badge.svg" alt="ci"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="license: MIT"></a>
</p>

![Two projects and three agents. One finishes, one stops to ask, and the sidebar shows which.](docs/assets/hero.gif)

## Install

```sh
cargo install --git https://github.com/stackedlol/flokr --locked
```

Needs tmux 3.4+ and Rust 1.88+, on macOS or Linux. [Setup](docs/setup.md)
covers each system step by step, from a fresh machine.

## Use

```sh
cd ~/code/my-project
flokr
```

`ctrl+b n` starts an agent. `ctrl+b s` opens another project. `ctrl+b q`
detaches, and every agent keeps running until `flokr` brings you back.

![Four agents on one job, and one prompt sent to all of them.](docs/assets/swarm.gif)

`flokr swarm spawn -n 4` puts four agents in one tab. `ctrl+b B` sends one
prompt to all of them.

## Docs

- [Setup](docs/setup.md): install on each system, add agents, logo font, troubleshooting
- [Usage](docs/usage.md): commands, keys, config
- [How it works](docs/how-it-works.md): the long version

---

flokr is one small binary on tmux: no daemon, no accounts, no telemetry. It
borrows its shape from [herdr](https://herdr.dev). The agents tree and logos
are ported from [herdr-icon-agent-ui](https://github.com/qintmb/herdr-icon-agent-ui),
and `flokr dagr` from [herdr-dagr](https://github.com/aemrebarut/herdr-dagr)
([notices](THIRD_PARTY_NOTICES.md)). MIT licensed.
