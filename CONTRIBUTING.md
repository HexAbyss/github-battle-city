# Contributing

Thanks for helping. github-battle-city is a Rust program that turns a GitHub contribution graph into an animated Battle City SVG, wrapped in a GitHub Action. The match is simulated in `src/battle.rs` and drawn in `src/render.rs`.

## Found something wrong?

You do not need to write code. [Open an issue](https://github.com/HexAbyss/github-battle-city/issues/new/choose) with the bug report form. Say what you ran, what you got and what you expected. The SVG itself, or the seed that made it, helps a lot: the same seed always gives the same match.

## Have a change?

Send a pull request. If you are not sure the idea fits, open an issue first and ask.

## Before you start

1. Look at the [open issues](https://github.com/HexAbyss/github-battle-city/issues). If your idea is not there, open one and say what you plan to do.
2. Work on a branch named `feat/...` or `fix/...`. Do not commit to `main`.
3. Keep the pull request small and about one thing.

## What every change should respect

- The output is one SVG that works through `<img>` on GitHub, so it is pure CSS keyframes. No scripts, no external files, no fonts.
- The result depends only on the contribution data and the seed. The same input gives the same file.
- Options are validated. Colors are hex only, so nothing from an option can end up as markup or CSS.
- Using the action stays a short workflow file. A new option needs a default that works.
- The action only reads the contribution graph. It does not need extra permissions or secrets, apart from an optional token for private contributions.
- Keep the original Battle City rules recognisable, but write the code yourself. No code from other implementations.
- Write the code, docs and commit messages in English.

## Building and testing

You need a recent stable Rust toolchain.

```sh
cargo test --locked
cargo clippy --release
```

To see a match, feed the binary a GraphQL response and an output spec:

```sh
gh api graphql -F login=<user> -f query="$(cat query.graphql)" | cargo run --release -- "dist/test.svg?seed=1"
```

It prints how long the match is, and how many times each side was destroyed. A change to the simulation should keep the player winning most fights and the match finishing within the cap, so run a handful of seeds and compare before and after. Open the SVG in a browser to look at it.

## Opening the pull request

- Say what changed and why, and how you tried it.
- Link the issue it closes with `Closes #N`.
- Fill in the pull request template.

A maintainer reviews and merges. Please do not merge your own pull request.

By contributing you agree your work is released under the [MIT licence](LICENSE), and that you follow the [Code of Conduct](CODE_OF_CONDUCT.md).
