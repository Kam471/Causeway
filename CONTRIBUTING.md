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
- **Private information:** check logs for your Windows user name and PC name.

## Reporting a problem

1. Check [docs/troubleshooting.md](docs/troubleshooting.md), then try the latest release.
2. Search the open and closed issues. If yours is open, add your logs and
   hardware there instead of opening another.
3. Otherwise, open one issue per problem, with both logs (see the top of the
   [README](README.md)), your GPU, Windows version and release.

Issues and pull requests go to this fork, `https://github.com/Kam471/Causeway`. A problem that
is SandBar's, Darner's or jaxe's own belongs on their repository, but nothing is posted there
from this fork unless its owner asks (see [AGENTS.md](AGENTS.md)).

## Sending a pull request

1. Make one change per pull request, on a branch from the latest `main`.
2. Follow the porting rules in [AGENTS.md](AGENTS.md): a switch that puts the old behaviour back,
   a unit test where the logic is pure, and a row in [docs/rig-launcher.md](docs/rig-launcher.md).
   Credit the source commit.
3. Say what you tested and what you didn't. For speed claims, give before and
   after numbers from the same scene, settings and hardware.

The build and tests passed only if the `check` job of the `CI` workflow did.
