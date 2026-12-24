# Reporting a security issue

[Report a vulnerability privately](https://github.com/oksushi/it-player-mac/security/advisories/new)
if a module or another input could compromise the player or the Mac.
Keep the details out of public issues and pull requests.

Include the affected commit or version, macOS version, processor, steps
to reproduce and the impact you observed. Remove personal paths and
private music from logs or examples. A minimal synthetic example is best.

The app reads modules in Rust. The native replay engine then plays and exports
them in a separate process, inside a macOS sandbox that blocks the network,
writing files, starting programs and reading your home folder. A way around
these limits is a security issue. Prefer modules from sources you trust.
