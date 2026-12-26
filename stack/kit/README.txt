HORNHOOF KEEL
macOS 13 or later with Docker Desktop, or Linux with Docker

GET STARTED

Open Terminal and run the downloaded script. Use the filename you saved.

  sh ~/Downloads/hornhoof-keel.sh

The installer remembers its default instance name. To select a different
instance, use the same prefix for every command.

  HORNHOOF_INSTANCE=my-ship sh ~/Downloads/hornhoof-keel.sh

On your first installation, press Enter three times to use 50% of the
CPU and memory available to Docker, a 20 GiB data quota and confirmation.
Choose option 4 for separate CPU and memory limits. Data grows as needed.
The quota covers application data. Docker images use additional space.

Choose a language. Enter your name, email address and ship name. A
subscription is optional. You can create tasks without one. Connect a
provider now or later in Crew. Talk to your first officer on the bridge.
When you are ready to review a plan, choose Prepare plan in the chat.
Review the proposed tasks and team before you approve them.
Completed project tasks earn materials for new modules in the shipyard.

MANAGE YOUR INSTALLATION

  sh ~/Downloads/hornhoof-keel.sh open
  sh ~/Downloads/hornhoof-keel.sh status
  sh ~/Downloads/hornhoof-keel.sh stop
  sh ~/Downloads/hornhoof-keel.sh login

Open starts an installed instance if needed. Login requests a one-time
owner sign-in link from a running instance and opens it in your browser.
If you want to copy the private link yourself, run:

  HORNHOOF_NO_OPEN=1 sh ~/Downloads/hornhoof-keel.sh login

Keep this link private. Do not paste it into a chat or a support request.

To update, run the new installer with the same instance name and choose
the update option. It keeps both data volumes and reuses the published
port of a running installation. To set limits directly, specify the CPU
and memory percentages followed by the data quota in GiB, for example:

  sh ~/Downloads/hornhoof-keel.sh install 50 75 20

Each instance uses its own network and two volumes. For example, my-ship
uses hornhoof-my-ship-data and hornhoof-my-ship-data-private. Back up both.
Named installations leave the older hornhoof-trading instance alone.

TEAM AND SERVICES

Invite a teammate from the crew panel. A personal invitation lasts 24 hours.
A local link works on this Mac. The owner can enable external access.
Mail is optional. For a mail-enabled installation, provide HORNHOOF_MAIL_KEY
and HORNHOOF_MAIL_FROM in the environment when installing. A later install or
update keeps them unless the environment gives new ones.
For Cloudflare Email Sending, also set HORNHOOF_MAIL_CLOUDFLARE_ACCOUNT
to the account ID and use a sending token and the verified sender address.
When the account setting is absent the sender uses Resend.
An email link works once for 10 minutes. A session lasts up to 30 days.
Signing out, restarting the server or disabling external access ends the
corresponding session.

Choose Claude, Codex, Kimi, GLM or Antigravity in the provider list.
OpenCode handles API and local model connections. Your selected account
or endpoint handles requests and may charge for use.

In Crew > Devices > Computers, click Add machine. Select the resource
shares and the target system. Copy the command and paste it into Terminal
(macOS or Linux) or PowerShell (Windows) on the new computer with Docker.
The command fetches the correct installer. Keep the command private.

The release channel serves install.sh, install.ps1 and the native kits at
/kits/<os>-<arch>/hornhoof.sh or hornhoof.ps1 (windows). build-kit.sh
stages the kit of KIT_PLATFORM (macos-arm64 by default, macos-amd64, linux-arm64,
linux-amd64, windows-amd64 or windows-arm64) under target/kit/channel. To stage an
existing release without rebuilding the image, run
bash stack/kit/channel.sh "$ZIP" "$SHA256" "$CHANNEL"
with the original ZIP checksum and the desired output directory.
Publish install.sh and both kits/macos-arm64 files, hornhoof.sh and
hornhoof.zip, together. Keep target/kit/hornhoof.sh for offline use.
Deploy matching kits for other targets alongside it. Serve only release files. For the
bundled web server mount the kits directory read-only at /app/dist/kits.
To use a separate HTTPS origin, set VITE_HORNHOOF_KIT_ORIGIN at build
time. A LAN-only fleet needs this channel because the private listener
accepts signed machine traffic only.

Use Crew > Devices > Phones to select a connected Android device.
Verify the model and account before taking any action on the device.
Stop all asks for confirmation. It pauses the clock and new work, and
interrupts requests where possible. Completed external actions stand.

This internal build has no Apple notarization.
