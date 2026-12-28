# Firewalker

**Control your HX Stomp XL from the couch.** Firewalker puts your pedal on your phone, tablet or computer, so you can
change presets, turn knobs and try out amps without bending down to it.

<p>
<img src="docs/screenshots/start.jpg" alt="The start page, with the state of the USB connection" width="190">
<img src="docs/screenshots/sound.jpg" alt="A preset with its snapshots and blocks" width="190">
<img src="docs/screenshots/knobs.jpg" alt="The knobs of an amp" width="190">
<img src="docs/screenshots/gear.jpg" alt="The list of amps and effects" width="190">
</p>

The pedal plugs into a small Raspberry Pi, and you open the app in your browser. There is no account, and nothing to
install on your phone.

    HX Stomp XL --USB-- Raspberry Pi --Wi-Fi-- your phone

## What you can do with it

- **Play:** change presets and snapshots, switch blocks on and off, and turn every knob. The app and the pedal follow
  each other
- **Try things out:** swap one amp for the next, drag blocks around, split the signal in two, and undo it all if it was
  better before
- **Know your gear:** see which real amp or pedal a model is based on, and what each knob does
- **Play along:** there is a tuner, and backing tracks come out of the same amp as your guitar. Slow them down to
  learn the hard parts
- **Keep your sounds safe:** back up the whole pedal, copy it to S3 if you like, and bring back how a preset was last
  week
- **Make it yours:** three looks, fifteen color palettes, and your own notes and photos

[The manual](docs/manual.md) shows all of it, page by page. No pedal at hand? **Offline** lets you look around without
one.

## Before you start

- **Make a full backup with HX Edit first.** Firewalker writes to your pedal, and a mistake in it can lose sounds or
  lock the pedal up until its power is pulled. Use it at your own risk: there is no warranty of any kind.
- **You need your own copy of HX Edit.** It is free from Line 6. The app needs some of its files to understand a real
  pedal, and [they are not part of this project](docs/raspberry-pi.md#line-6s-files).
- **Keep it on your own network.** Do not make it reachable from the internet. Everybody in your
  network can use it, unless you [switch the passcode on](docs/raspberry-pi.md#how-it-runs).
- **Some of it is still waiting for its first real pedal.** So far it was tried with one HX Stomp XL, on firmware 3.80.
  [This list](docs/pedal.md#not-tried-on-a-real-pedal) says what only the pretend pedal has seen.

## From nothing to a working pedal

You need the pedal, a USB cable, a Raspberry Pi that can run the **64-bit** Raspberry Pi OS (Lite is enough), and a PC
or a Mac for HX Edit. Below, the Pi is called `firewalker`, and `you` is your login there.

1. **Install HX Edit** from Line 6's website, connect the pedal, and make that backup. Then close HX Edit: only one
   program can use the pedal at a time.
2. **Put the system on a card** with Raspberry Pi Imager. Choose one that says **64-bit**, and set the name of the Pi,
   your login, your Wi-Fi **with its country**, and SSH. Put the card into the Pi and switch it on.
3. **Get Firewalker.** Open a terminal on the PC or Mac. The first line takes you to the Pi, and the others are for
   there:

       ssh you@firewalker.local
       curl -fLO https://github.com/cmeisinger/firewalker/releases/latest/download/firewalker-pi-64bit.tar.gz
       sha256sum firewalker-pi-64bit.tar.gz

   The last one shows a long number. It has to be the same as the one after `sha256:` beside this file on the page of
   the [newest release](../../releases/latest). If it is not, delete the file and fetch it again.
4. **Install it,** still there:

       tar -xf firewalker-pi-64bit.tar.gz
       sudo sh firewalker/install.sh

5. **Copy Line 6's files.** On the PC or Mac that has HX Edit, open `http://firewalker.local` in a browser. The page
   there asks for HX Edit's folder and copies what it needs, once. These files are Line 6's, so keep them to yourself.
6. **Plug the pedal into the Pi,** and open `http://firewalker.local` on your phone. Go to **Settings**, then
   **Backups**, and make a **Full system backup**.

That's it. Pick up your guitar! [The first ten minutes](docs/manual.md#the-first-ten-minutes) take it from here. Later
versions install [from the app](docs/manual.md#updates).

## Where to find the rest

| If you want to… | Read |
|---|---|
| use the app, or something does not work | [The manual](docs/manual.md) |
| look after the Pi, add HTTPS, or give it a Wi-Fi of its own | [On the Raspberry Pi](docs/raspberry-pi.md) |
| know where backups go, or copy them to S3 | [Backups, S3 and files](docs/backups.md) |
| correct a name, or add your own photos | [Names, notes and pictures](docs/gear.md) |
| build it yourself, also on a PC or a Mac | [Building](docs/building.md) |
| change the code, or help | [Working on it](docs/developing.md) and [CONTRIBUTING.md](CONTRIBUTING.md) |
| report a security hole | [SECURITY.md](SECURITY.md) |

## Thanks, and the small print

Firewalker speaks to the pedal with the help of [tonepush](https://github.com/crmne/tonepush), and the first names of
gear came from [helixhelp.com](https://helixhelp.com/models). Thank you! Much of the code was written with AI.

The code, texts and drawings are under the [Apache License 2.0](LICENSE). [NOTICE](NOTICE) says what that does not
cover: photos, which keep their own licenses, Line 6's files, which are not here, and the names of others.
[THIRD-PARTY-LICENSES](THIRD-PARTY-LICENSES) has the libraries in the program.

This project is not made, endorsed or supported by Line 6 or Yamaha Guitar Group, and not connected with them. Line 6,
Helix, HX Stomp and HX Edit are trademarks of Yamaha Guitar Group, and Raspberry Pi is a trademark of Raspberry Pi
Ltd. All other names of products and makers belong to their owners too. They are used only to say what a model is
based on.
