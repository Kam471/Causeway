# Contributing

Thank you for helping. One person reviews every pull request, so the most useful
thing you can do is make yours quick to check. Often, that means testing someone
else's pull request instead of opening another.

**Using a coding agent?** It must follow [AGENTS.md](AGENTS.md). You're
responsible for what it posts: read the change and the description before they
go up.

## Never post

- **Anything from the game:** no files, code, shader dumps or disassembly
  ([docs/asset-policy.md](docs/asset-policy.md)). Screenshots must not be
  committed.
- **Gameplay or cutscene videos:** don't attach them to issues, pull requests
  or discussions.
- **Screenshots:** describe the problem in words and attach the log first. Add
  a screenshot only when the fault is visual and hard to describe (corruption,
  wrong colours, missing surfaces), cropped to the fault, with the time it
  happened so it can be matched to the log.
- **Where to get the game:** don't ask for or share links or sources.
- **Private information:** remove personal paths, device and account names, network addresses and invites from logs.

## Reporting a problem

1. Check the [Windows install guide](docs/install.md) and latest release, or the
   [Mac preview guide](docs/macos.md) and the commit you built.
2. Search the open and closed issues. If yours is open, add your logs and
   hardware there instead of opening another.
3. Otherwise, open one issue per problem. For Windows include the relevant
   lines of `play\logs\play.log`, your GPU, driver, Windows version and release.
   For macOS include the commit, OS version, chip, memory and first failing
   check. For a guest failure also give the Wine version and graphics runtime.
   Review the relevant Console lines before sharing them.

Issues and pull requests go to this repository. A problem that belongs to another fork goes to
that fork's own repository, but nothing is posted there from this one unless its owner asks (see
[AGENTS.md](AGENTS.md)).

## Sending a pull request

1. Make one change per pull request, on a branch from the latest `main`.
2. Follow the porting rules in [AGENTS.md](AGENTS.md): a switch that puts the old behaviour back,
   a unit test where the logic is pure, a row in `launcher/src/features.ts` and
   [docs/switches.md](docs/switches.md). Credit the source commit.
3. No title data in the code: addresses, code bytes and hashes go through `crates/larp-title`
   ([docs/asset-policy.md](docs/asset-policy.md)).
4. Say what you tested and what you didn't. For speed claims, give before and
   after numbers from the same scene, settings and hardware.

The build and tests passed only if the `CI` workflow did.
