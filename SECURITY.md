# Reporting a security issue

[Report a vulnerability privately](https://github.com/oksushi/it-player-mac/security/advisories/new)
if a module or another input could compromise the player or the Mac.
Keep the details out of public issues and pull requests.

Include the affected commit or version, macOS version, processor, steps
to reproduce and the impact you observed. Remove personal paths and
private music from logs or examples. A minimal synthetic example is best.

The player uses a native replay engine. Its worker process runs with your
permissions and has no security sandbox. Only open modules you trust.
