# Firewalker

**Control your HX Stomp XL from the couch.** Change presets, turn knobs and try out amps on your phone, tablet or
computer, without bending down to the pedal.

<p>
<img src="docs/screenshots/start.jpg" alt="The start page, with the state of the USB connection" width="190">
<img src="docs/screenshots/sound.jpg" alt="A preset with its snapshots and blocks" width="190">
<img src="docs/screenshots/knobs.jpg" alt="The knobs of an amp" width="190">
<img src="docs/screenshots/gear.jpg" alt="The list of amps and effects" width="190">
</p>

[Photos of the gear](docs/photo-credits.md): who took them, and their licenses.

The pedal plugs into a Raspberry Pi, a computer about the size of a deck of cards, and you open the app in your browser.
There is no account, and nothing to install on your phone. Setting up the Pi takes a few commands, which you can copy
from this page.

    HX Stomp XL --USB-- Raspberry Pi --Wi-Fi-- your phone

Firewalker is a free, open source project, not made, endorsed or supported by Line 6 or Yamaha Guitar Group.

## What you can do with it

- **Play:** change presets and snapshots, and switch blocks on and off. Put your songs in a set list, and go from one to
  the next. What you do on the pedal shows in the app, too
- **Try things out:** go from one amp to the next, drag blocks around, or split the signal in two. If it was better
  before, undo it
- **Know your gear:** see which real amp or pedal a model is based on, and what each knob does
- **Play along:** backing tracks come out of the same amp as your guitar. Slow them down to learn the hard parts, or
  let a loop get faster each time around. There is a tuner, too
- **Keep your ideas:** record what you play with one tap, both the finished sound and the guitar alone
- **Keep your sounds safe:** back up the whole pedal, and go back to an earlier version of a preset
- **Make it yours:** choose from three looks and fifteen color palettes, and add your own notes and photos

[The manual](docs/manual.md) shows all of it, page by page. No pedal at hand? You can try the app with a pretend one,
[on a PC or a Mac](docs/building.md#with-a-pretend-pedal) or on the Pi.

## Before you start

- **Make a full backup with HX Edit first.** Firewalker writes to your pedal, and a mistake in it can lose sounds or
  lock the pedal up until its power is pulled. Use it at your own risk: there is no warranty of any kind.
- **You need your own copy of HX Edit.** It is free from Line 6. The app needs some of its files to understand a real
  pedal, and [they are not part of this project](docs/raspberry-pi.md#line-6s-files).
- **Keep it on your own network.** Do not make it reachable from the internet. Everybody in your network can use it,
  unless you [switch the passcode on](docs/raspberry-pi.md#how-it-runs).
- **It is made for the HX Stomp XL,** and was tried with one, on firmware 3.80, and with no other pedal.
- **Some of it is still waiting for its first real pedal,** such as set lists, kept blocks, importing a whole setlist,
  adding impulse responses, changing the pedal's own settings, and restoring anything but presets.
  [Here is the whole list](docs/pedal.md#not-tried-on-a-real-pedal).

## From nothing to a working pedal

You need the pedal, a USB cable, a Raspberry Pi with Raspberry Pi OS (Lite is enough), and a PC or a Mac for HX Edit.
Below, the Pi is called `firewalker`, and `you` is your login there.

1. **Install HX Edit** from Line 6's website, connect the pedal, and make a full backup. Then close HX Edit: only one
   program can use the pedal at a time.
2. **Put the system on a card** with Raspberry Pi Imager. For a Pi 3, 4, 5 or Zero 2 W, choose Raspberry Pi OS that says
   **64-bit**, and for an older one **32-bit**. Before it writes the card, Imager asks for some settings:
   - the name of the Pi, here `firewalker`
   - your login and a password
   - your Wi-Fi, **with its country**
   - SSH, which has to be on: it lets you type commands on the Pi from another computer

   Then put the card into the Pi and switch it on. The first start takes a few minutes.
3. **Get Firewalker.** On the PC or Mac, open a terminal: it is called PowerShell on Windows, and Terminal on a Mac. Log
   in to the Pi:

       ssh you@firewalker.local

   If it asks whether to go on connecting, type `yes`. Then type your password, which does not show. From here on, what
   you type runs on the Pi. Fetch the package, and if you chose the **32-bit** system, write `32bit` in place of
   `64bit`, here and in step 4:

       curl -fLO https://github.com/cmeisinger/firewalker/releases/latest/download/firewalker-pi-64bit.tar.gz
       sha256sum firewalker-pi-64bit.tar.gz

   The last line shows a long number. It has to be the same as the one after `sha256:` beside this file on the page of
   the [newest release](../../releases/latest). If it is not, delete the file and fetch it again.

   Nobody has tried the 32-bit package on a real Pi yet.
4. **Install it,** in the same window:

       tar -xf firewalker-pi-64bit.tar.gz
       sudo sh firewalker/install.sh

5. **Copy Line 6's files.** On the PC or Mac that has HX Edit, open `http://firewalker.local` in a browser. The page
   there asks for HX Edit's folder and copies what it needs. These files belong to Line 6, and HX Edit's own license
   applies: read it first, and do not pass them on.
6. **Plug the pedal into the Pi,** and open `http://firewalker.local` on your phone. Tap the three lines at the bottom
   right, then **Settings** and **Backups**, and make a **Full system backup**.

That's it. Pick up your guitar! [The first ten minutes](docs/manual.md#the-first-ten-minutes) in the manual go on from
here. You can install later versions [from the app](docs/manual.md#updates).

## Where to find the rest

| If you want to… | Read |
|---|---|
| use the app, or something does not work | [The manual](docs/manual.md) |
| learn how a sound is built | [Three sounds to build](docs/three-sounds.md) |
| look after the Pi, add HTTPS, or give it a Wi-Fi of its own | [On the Raspberry Pi](docs/raspberry-pi.md) |
| know where backups go, or copy them to S3 | [Backups, S3 and files](docs/backups.md) |
| correct a name, or add your own photos | [Names, notes and pictures](docs/gear.md) |
| build it yourself, also on a PC or a Mac | [Building](docs/building.md) |
| write an app of your own that talks to the server | [The API](docs/api.md) |
| change the code, or help | [Working on it](docs/developing.md) and [CONTRIBUTING.md](CONTRIBUTING.md) |
| report a security hole | [SECURITY.md](SECURITY.md) |

## Thanks, and the small print

Firewalker speaks to the pedal with the help of [tonepush](https://github.com/crmne/tonepush) (MIT), and many names of
real gear were first gathered from [helixhelp.com](https://helixhelp.com/models). Thank you! Much of the code was
written with AI.

The code, texts and drawings are under the [Apache License 2.0](LICENSE). [NOTICE](NOTICE) says what that does not
cover: photos, which keep their own licenses, Line 6's files, which are not here, and the names of others.
[THIRD-PARTY-LICENSES](THIRD-PARTY-LICENSES) has the libraries in the program.

Line 6®, Helix® and HX® are trademarks or registered trademarks of Yamaha Guitar Group, Inc. in the U.S. and/or other
jurisdictions. Raspberry Pi is a trademark of Raspberry Pi Ltd. All other names of products and makers belong to their
owners too. They are used only to say what a model is based on. None of these owners has anything to do with this
project.
