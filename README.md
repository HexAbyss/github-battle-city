# github-battle-city

Your GitHub contribution graph as a Battle City battlefield: your tank fights enemy tanks, the contributions are the walls in the crossfire, and the match is written out as an animated SVG, like a contribution snake.

Your tank is the yellow one. It has two jobs: destroy every contribution and destroy the 20 enemy tanks that come at it, three at a time. The enemies are the four kinds of the original game: basic, fast, power (fast bullets that break more wall) and armor (four hits to go down). Every so often one flashes, and shooting it drops a star. Each star upgrades your tank in three steps, like the original: faster bullets, two bullets at a time, then bullets that take two hit points off a wall. A lost tank loses its stars.

The enemies hunt, flank and wander, miss shots, dodge and shoot walls to open space. Your tank aims at where an enemy will be, dodges bullets and shoots enemy bullets down. A graph filled every day becomes a solid wall they dig through, and an empty one is an open field. The loop ends when the last wall and the last enemy are gone, so its length depends on the graph: about two to three minutes for a typical year, and five minutes at most. The match is different every 12 hours and the same seed always gives the same file.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/HexAbyss/github-battle-city/output/battle-city-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="https://raw.githubusercontent.com/HexAbyss/github-battle-city/output/battle-city.svg" />
  <img alt="A tank clearing a GitHub contribution graph" src="https://raw.githubusercontent.com/HexAbyss/github-battle-city/output/battle-city.svg" />
</picture>

## Usage

Add a workflow to your profile repository (the one named like your user). It builds the images every 12 hours and publishes them to an `output` branch.

```yaml
# .github/workflows/battle-city.yml
name: Generate Battle City

on:
  schedule:
    - cron: "0 */12 * * *"
  workflow_dispatch:
  push:
    branches: [main]

permissions:
  contents: write

jobs:
  generate:
    runs-on: ubuntu-latest
    steps:
      - uses: HexAbyss/github-battle-city@main
        with:
          # Optional. Defaults to the owner of this repository.
          github_user_name: ${{ github.repository_owner }}

          # Optional. One file per line, options as a query string:
          #   palette      github, github-dark or github-light
          #   color_tank   your tank color, hex like #2f6feb
          #   color_enemy  enemy tanks color, hex
          #   seed         a number, fixes the match (by default it changes every 12 hours)
          #   color_walls  5 hex colors, the first (floor) is ignored because the floor is transparent, then walls from level 1 to 4
          outputs: |
            dist/battle-city.svg
            dist/battle-city-dark.svg?palette=github-dark

      - uses: crazy-max/ghaction-github-pages@v4
        with:
          target_branch: output
          build_dir: dist
        env:
          GITHUB_TOKEN: ${{ secrets.GITHUB_TOKEN }}
```

Then use the images in your README, with dark mode support:

```html
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/<user>/<user>/output/battle-city-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="https://raw.githubusercontent.com/<user>/<user>/output/battle-city.svg" />
  <img alt="Battle City contribution graph" src="https://raw.githubusercontent.com/<user>/<user>/output/battle-city.svg" />
</picture>
```

With no `with:` block the action reads the repository owner's graph and writes the two default files above.

## Development

The binary takes the output specs as arguments and the GraphQL response for `query.graphql` on stdin. With no arguments it prints the grid as text.

```sh
gh api graphql -F login=<user> -f query="$(cat query.graphql)" | cargo run
```
