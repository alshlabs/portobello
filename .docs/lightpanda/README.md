# Lightpanda

[Lightpanda](https://github.com/lightpanda-io/browser), a headless browser, from its GitHub releases. Linux and macOS only; `lightpanda` fails on Windows.

Lightpanda has no self-updater. Portobello intercepts `update` and `upgrade` and handles them itself. Every other argument goes to Lightpanda (`fetch`, `serve`, `mcp`, `agent`, ...).

```bash
lightpanda                       # run lightpanda
lightpanda update                # install the newest release (`upgrade` works too)
lightpanda update --force        # download again even if up to date
lightpanda update --check        # only report whether an update is available
```

Installing a specific version (`lightpanda upgrade <version>`) isn't supported. Release checks use GitHub's unauthenticated API, which allows 60 requests an hour.

Lightpanda's telemetry is left at its default; set `LIGHTPANDA_DISABLE_TELEMETRY=true` to turn it off.

## How installs work

Lightpanda ships as a single native binary. Portobello downloads the build for your platform, checks it against the publisher's SHA-256, and installs it into a new `versions/<version>` folder before switching to it, so a failed download leaves the working version alone.

```text
$PORTOBELLO_HOME/lightpanda/
├── versions/<version>/lightpanda
└── channels/latest
```

Versions no longer used by any channel are removed.

To start from scratch, delete `$PORTOBELLO_HOME/lightpanda`. It's reinstalled the next time you run it.
