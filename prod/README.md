# Running NyxDB for real

How to keep NyxDB running on a server or an always-on PC: Docker, a Linux
service, Windows, TLS, and backups. For what each setting does, see
[doc/USAGE.md](../doc/USAGE.md#3-configuration).

## Docker

```bash
docker compose -f prod/docker-compose.yml up -d --build
```

The image builds the release binary with the exact dependency versions in
`Cargo.lock`, runs it as an unprivileged `nyxdb` user, keeps data in the
`nyxdb-data` volume (`/data`) and listens on port 5984. Set the login in
`docker-compose.yml` rather than relying on a generated one:

```yaml
    environment:
      NYXDB_USER: admin
      NYXDB_PASSWORD: choose-a-long-password
```

## Linux service (systemd)

Put the `nyxdb` binary from the
[latest release](https://github.com/hrach-gevorgyan/nyxdb/releases/latest) in
`/usr/local/bin`, create a user, and add `/etc/systemd/system/nyxdb.service`:

```ini
[Unit]
Description=NyxDB sync server
After=network.target

[Service]
User=nyxdb
Environment=NYXDB_DATA=/var/lib/nyxdb
Environment=NYXDB_ADDR=127.0.0.1:5984
EnvironmentFile=/etc/nyxdb.env
ExecStart=/usr/local/bin/nyxdb
Restart=on-failure
# Exit codes 2 (bad setting), 3 (store damaged or unreadable) and 4 (can't
# listen) won't fix themselves: don't restart in a loop, look at the log.
RestartPreventExitStatus=2 3 4

[Install]
WantedBy=multi-user.target
```

```bash
sudo useradd --system --home /var/lib/nyxdb --create-home nyxdb
printf 'NYXDB_USER=admin\nNYXDB_PASSWORD=choose-a-long-password\n' | sudo tee /etc/nyxdb.env
sudo chmod 600 /etc/nyxdb.env
sudo systemctl enable --now nyxdb
journalctl -u nyxdb -f
```

## Windows

Run `nyxdb.exe` from a folder you own, with its settings as environment
variables; to start it with Windows, create a Task Scheduler task that runs
it "at log on" (or "at startup" as a service account). Stopping it any way
you like is safe — Ctrl+C, closing the window, or ending the process: every
acknowledged write is already on disk.

## TLS: put a reverse proxy in front

NyxDB speaks plain HTTP, and HTTP Basic auth sends the password with every
request. On a trusted network (home LAN, VPN) that's fine; before exposing
it to the internet, terminate TLS in front of it. With
[Caddy](https://caddyserver.com), which gets certificates by itself, the whole
configuration is:

```
sync.example.com {
    reverse_proxy 127.0.0.1:5984
}
```

Keep NyxDB itself on `127.0.0.1` so only the proxy can reach it. Long-lived
`_changes` requests need no special proxy settings: NyxDB sends heartbeats.

## Limits that protect it

On by default, each adjustable with an environment variable: request body
size (256 MB), request time (300 s), header time (30 s), idle keep-alive
connections (120 s), open connections (256), requests in progress (512).
`_changes` feeds from authenticated clients are exempt from the request time
and the in-progress cap. There is no per-client rate limit; for an
internet-facing server, add one in the proxy.

## Backups

The data folder also holds the devices' keys: keep backups of it private.
Everything is in the data folder (`NYXDB_DATA`): `nyxdb.sqlite` (plus its
`-wal` file while running), the `att/` folder of attachment files, and
`credentials.json` if the password was generated. The simplest consistent
backup is to stop NyxDB, copy the folder, and start it again. Restoring is
the same in reverse.

A replicating client is a backup too: every synced PouchDB holds a full
copy of its databases, and syncing it to a fresh NyxDB restores them.

## Watching it

NyxDB logs to stdout (`RUST_LOG=info` by default; `info,tower_http=debug` adds
one line per request). Worth watching:

- `request failed: …` — a 500, with its cause;
- `attachment migration finished` / `swept …` — background upkeep;
- exit code 3 at startup — the store can't be opened or is damaged; the
  message says why. Move the data folder aside and start fresh, then sync
  from a client to restore.
