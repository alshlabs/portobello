# Orca

`portobello orca` runs a headless [Orca](https://github.com/stablyai/orca) server on Linux, with its web client. It downloads and updates Orca for you, and pairs every browser automatically (no pairing links), so it can sit behind your own authentication (for example nginx with SSO). It fails on other platforms.

```bash
orca serve                       # serve Orca on http://127.0.0.1:6768 (installs Orca on first run)
orca serve --port 8080           # ...on http://127.0.0.1:8080
orca serve --address 0.0.0.0     # ...on port 6768 of every interface (no authentication!)
orca update                      # install the latest Orca if it's newer than the installed one
orca update --force              # ...even if it's up to date
orca update --check              # only check for a newer Orca (same as `orca version`)
orca version                     # show the installed and latest Orca versions
orca status                      # anything else goes to Orca's CLI, e.g. `orca pair devices`
```

Other `serve` options go to Orca (`--supervise`, `--json`, ...; see `orca serve --help`). `--bind`, `--pairing-address` and `--mobile-pairing` are refused, because Orca stays on loopback.

## Requirements

- Linux on x64 or arm64, with the libraries an Electron app needs
- `Xvfb` (e.g. `apt install xvfb`). Orca starts its own Xvfb when it uses its Electron server or renders browser panes.
- About 800 MB of disk per install, plus about 300 MB while downloading
- Optional: `setpriv` (util-linux, installed on most distributions), so Orca is stopped even if `portobello` is killed outright

## How installs work

On first run, Portobello downloads the latest Orca AppImage from GitHub, checks it against the sha512 in the release's `latest-linux.yml`, and extracts it (no FUSE needed) into `$PORTOBELLO_HOME/orca/versions/<version>-<id>`.

Every install goes into a new folder, and `current` is switched to it atomically, so a failed download or extraction leaves the working install alone. A server that is already running keeps using its own folder until you restart it. An old install is removed by a later `update` once no process is running from it.

```text
$PORTOBELLO_HOME/orca/
├── current -> versions/<version>-<id>
└── versions/           # extracted Orca AppImages
```

## How `serve` works

```
browser ──▶ nginx (TLS + SSO) ──▶ portobello proxy ──▶ Orca
                                  127.0.0.1:6768       127.0.0.1:<random port>
```

1. Orca starts with `--bind 127.0.0.1` on a random free port, so it is never reachable from the network. As root, `--no-sandbox` is added, which Chromium needs to start.
2. Once Orca answers, the proxy pairs with it once, as a client, and saves that pairing in `~/.config/portobello/orca/pairing.json` (private to the user). Later starts reuse it. Every 5 minutes it checks that Orca still accepts the pairing, and pairs again if it doesn't (for example after a revoke).
3. The proxy on `<--address>:<--port>` (default `127.0.0.1:6768`) passes everything to Orca, including its WebSocket. The one change is to Orca's web client page (`/web-index.html`, also served as `/index.html`; `/` redirects there). The proxy adds a small script to it that hands the page that pairing, addressed to the host the browser used: `X-Forwarded-Host` (or `Host`) and `X-Forwarded-Proto`, giving `wss://` behind HTTPS. The script puts the pairing in the URL fragment, where the web client looks for one, so it never reaches a server log. It does nothing if the browser already saved a pairing for this Orca, or the URL already has one.
4. The browser saves the pairing, then registers a device key of its own, so each browser shows up once as its own "Web browser" device in `orca pair devices`.

Why not a cookie: Orca's web client has no cookie or header to inject. It authenticates inside an end-to-end encrypted WebSocket session, using a pairing code it reads from the page URL. And a pairing link from `orca pair` is single-use: the first browser that registers a key from it retires it. So the proxy exchanges a link for a lasting pairing (through `orca environment add`), which any number of browsers can share.

`serve` passes SIGINT, SIGTERM, SIGHUP and SIGQUIT on to Orca and exits with Orca's exit code. Messages from Portobello go to stderr, so `orca serve --json` still prints only Orca's JSON on stdout.

## Security

The proxy has no authentication of its own. Anything that can open a connection to it gets full access to Orca, including terminals running as the user `portobello` runs as. By default it only listens on `127.0.0.1`; with `--address` it listens where you say (and warns at startup if that isn't loopback). Behind the proxy, Orca's own checks on client addresses don't apply, because every connection reaches Orca from the proxy on loopback. So:

- **Put authentication in front of it for every path.** That includes the WebSocket upgrade on `/` and static assets, not just the page.
- **Every authenticated user is the same paired Orca device**, with full shell access. Your SSO policy decides who gets a shell on this machine.
- **Local users and processes on this machine** can reach `127.0.0.1` directly, without going through nginx.
- **The pairing ends up in browser storage.** To cut off one browser, find it in `orca pair devices` and run `orca pair revoke <id>`. To replace the shared pairing, revoke its device (the one in the `paired with Orca as device <id>` log line); the proxy pairs again within 5 minutes. Deleting `~/.config/portobello/orca/pairing.json` and restarting does the same at once.

## nginx

```nginx
map $http_upgrade $connection_upgrade {
  default upgrade;
  ''      close;
}

server {
  listen 443 ssl;
  server_name orca.example.com;
  # ssl_certificate ...;

  location / {
    # Your SSO here, covering this whole location, e.g.:
    # auth_request /oauth2/auth;
    # error_page 401 = /oauth2/sign_in;

    proxy_pass http://127.0.0.1:6768;
    proxy_http_version 1.1;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection $connection_upgrade;
    proxy_read_timeout 1d;
    proxy_send_timeout 1d;
    proxy_buffering off;
  }
}
```

Serve it at the root of a host name. The web client connects to `wss://<host>/`, so a sub-path such as `/orca/` won't work.

## Running as a systemd service

```ini
# ~/.config/systemd/user/orca.service
[Unit]
Description=Orca headless server
After=network-online.target

[Service]
Environment=PORTOBELLO_HOME=%h/.local/portobello/home
ExecStart=%h/.local/portobello/portobello orca serve --supervise --port 6768
Restart=on-failure

[Install]
WantedBy=default.target
```

```bash
systemctl --user enable --now orca
loginctl enable-linger "$USER"          # keep it running after you log out

# Update: install the new version, then restart onto it
PORTOBELLO_HOME="$HOME/.local/portobello/home" portobello orca update && systemctl --user restart orca
```

Prefer this unit over `orca serve service install`. Orca's own service installer records the path of the versioned install, which a later update removes. It also skips the proxy.
