# Security

This action runs in your workflow with a token that can read your contribution graph, and it writes files that other people open in their browsers. A flaw in it can matter, so please report it privately.

## Reporting

Use **Security > Report a vulnerability** on this repository's GitHub page. Please do not open a public issue for it. Say what you found, how to reproduce it and which version or commit you used.

A maintainer will answer as soon as they can, and will tell you what is planned. This is a small project, so there is no fixed response time.

## What is in scope

- Code in this repository: the Rust program, `action.yml` and the workflows.
- The SVG it writes. Nothing from the options or the contribution data should be able to inject markup, CSS or scripts into it.
- What the action does with the token it is given.

## Staying safe as a user

- The action only needs the default `github.token`, or a personal access token if you want private contributions counted. Give a personal token the least it needs to read your profile data and nothing more, and keep it in a repository secret.
- Pin the action to a release tag or a commit instead of `@main` if you want updates to be a decision.
- The SVG has no scripts and loads nothing from the network.
