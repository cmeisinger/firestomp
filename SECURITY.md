# Security

## Telling about a hole

Please do not open a public issue. On GitHub, open the **Security** tab of this repository and choose **Report a
vulnerability**. Say which version it is, how the server was started, and how to see the hole. Leave out your own
passcode, keys and addresses.

This is made in spare time, so an answer can take some days. Only the newest release gets repairs.

## What it is made for

The server is for a network at home that you trust, or the Raspberry Pi's own Wi-Fi. **Do not make it reachable from the
internet.**

- Without HTTPS the connection is not encrypted. Somebody on the same network could read the passcode.
- With `--no-passcode`, every device on the network can change and save presets. The installer for the Raspberry Pi sets
  this, and `/etc/firewalker.conf` is where to take it out.
- `--view-only` protects the pedal. What the server keeps can still be changed, such as favorites, notes and tracks.

Holes are, for example: another website reaches the server through somebody's browser, a device gets in without the
passcode, a file or a message makes the server write where it should not or stop, an update installs something that is
not a release of this project, or a key can be read or gets into a copy.
