# opencode

[opencode](https://github.com/anomalyco/opencode), from its GitHub releases, as a native binary.

opencode would normally update itself, installing new versions outside `$PORTOBELLO_HOME`. Portobello turns its auto-updater off (`OPENCODE_DISABLE_AUTOUPDATE=1`) and handles `update` and `upgrade` itself. Every other argument goes to the harness.

Portobello installs the newest stable opencode release from GitHub: the right build for your OS and CPU, including the `baseline` build on x64 CPUs without AVX2.

```bash
opencode                         # run opencode
opencode update                  # install the newest stable release (`upgrade` works too)
opencode update --force          # download again even if up to date
opencode update --check          # only report whether an update is available
```

Installing a specific version (`opencode upgrade <version>`) and `--method` aren't supported. Release checks use GitHub's unauthenticated API, which allows 60 requests an hour.

After an update, restart running sessions to use the new version. opencode keeps a background server running between sessions; the next `opencode` you start replaces it with the new version.

## How installs work

opencode ships as a single native binary. Portobello downloads the build for your platform, checks it against the publisher's SHA-256, and installs it into a new `versions/<version>` folder before switching to it, so a failed download leaves the working version alone.

```text
$PORTOBELLO_HOME/opencode/
├── versions/<version>/opencode
└── channels/latest
```

Versions no longer used by any channel are removed.

To start from scratch, delete `$PORTOBELLO_HOME/opencode`. It's reinstalled the next time you run it.
