HORNHOOF KEEL 0.3.3
macOS 13 or later on Apple Silicon, with Docker Desktop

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
and HORNHOOF_MAIL_FROM in the environment when installing or updating.

Choose Claude, Codex, Kimi, GLM or Antigravity in the provider list.
OpenCode handles API and local model connections. Your selected account
or endpoint handles requests and may charge for use.

To link installations, open Crew > Devices > Computers on the source Mac.
Enable its HTTPS address, select the profiles to share and create a
single-use link. Paste it into Connect computer on the destination Mac.
Only share access with people you trust. You can revoke each link.

Use Crew > Devices > Phones to select a connected Android device.
Verify the model and account before taking any action on the device.
Stop all asks for confirmation. It pauses the clock and new work, and
interrupts requests where possible. Completed external actions stand.

This internal build has no Apple notarization.
