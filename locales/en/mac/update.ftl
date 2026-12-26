### The update check: a newer release found, shown in the menu bar and in About.

## Update available

# Item in the menu bar menu when a newer release is out; it opens that release's page. $version is the release, such as 2.1.0.
update-menu-available = Update Available: { $version }…
# Button in About when a newer release is out; it opens that release's page in the browser.
update-open-release = Open Release Page

## Update ready to install

# Item in the menu bar menu when a newer release is downloaded and verified; it installs it and restarts Notchling. Same words as the Chat header button. $version is the release, such as 2.1.0.
update-menu-ready = Restart to Update { $version } →
# Filled pill button at the right of the Chat header when a newer release is downloaded and ready; a click installs it and restarts Notchling. The arrow is part of the label.
update-button = Restart to Update →
# Tooltip of the Update button in the Chat header. $version is the release it installs.
update-button-tip = Install Notchling { $version } and restart
# Added to the button's tooltip when agents are working. $count is how many turns the restart cuts off.
update-button-pauses = { $count ->
    [one] { $count } agent is working; the restart cuts off its turn
   *[other] { $count } agents are working; the restart cuts off their turns
}
# Added to the tooltip of the Update button while shell jobs run: the restart ends them for good. $count is how many. A full stop follows.
update-button-shells = { $count ->
    [one] { $count } shell job is running; the restart stops it, and it doesn't continue
   *[other] { $count } shell jobs are running; the restart stops them, and they don't continue
}
# Tooltip of the dot in the Chat header while a newer release downloads. $version is the release.
update-downloading-tip = Downloading Notchling { $version }…
# Button in About when a newer release is downloaded and ready to install.
update-install = Install Update
# Tooltip of the Chat header update button and a line in About when the last install failed or was refused; the button tries again. $why is the reason, such as "the update is signed by another team".
update-failed = The last update didn't install: { $why }. Click to try again.
# The reason ($why) in update-failed when the downloaded update's files can't confirm which developer team must have signed it, so Notchling refused to install it. Lowercase, no final period: it goes inside update-failed.
update-release-unchecked = the release's signing team couldn't be checked
