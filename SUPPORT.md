# Support

## The image does not show up or looks old

1. Open the Actions tab of your profile repository and check that the workflow ran without errors. Run it by hand with **Run workflow** after adding it.
2. The files are published to the `output` branch. Open `battle-city.svg` there to see that it exists.
3. GitHub caches images. `raw.githubusercontent.com` keeps a file for about five minutes, and README images go through GitHub's image proxy on top of that. Wait a few minutes before assuming nothing changed.
4. The match changes every 12 hours. To get a new one right away, add `seed=<any number>` to the output spec.

## The graph is missing contributions

The default `github.token` only sees public contributions. To count private ones, create a personal access token that can read your profile, save it as a repository secret and pass it as `github_token`. Your profile must also have **Private contributions** turned on.

## The workflow fails when it pushes

If other workflows push to the same `output` branch, a push can be rejected because the branch moved. Pull with `git pull --rebase` and push again, and retry a few times.

## Still stuck

Open a [bug report](https://github.com/HexAbyss/github-battle-city/issues/new/choose) with the workflow log and the output line you used.
