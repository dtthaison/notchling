# Runner setup on m1

**Status** — untried.

A machine is optional: without one the Builder's checks run in the sandbox on the Mac that runs Notchling, all but the phone app's.

A check that runs the change's own code can be fooled by that code, so the review must look for it.

## Maintainer steps

2. **m1: the runner user and folders.** Do this after lane 0 merges `docs/agents/runner-setup.md`, as an admin on m1:
   - `sudo sysadminctl -addUser notchling-agent -fullName "Notchling Agent" -shell /usr/bin/false -password -` (type a random password and do not keep it). Not an admin. Then `sudo dscl . create /Users/notchling-agent IsHidden 1`.
   - Keep it out of Remote Login: System Settings, General, Sharing, Remote Login, "Only these users", without `notchling-agent`.
   - `sudo dseditgroup -o create notchling-checks`, then `sudo dseditgroup -o edit -a sondoan -t user notchling-checks`, and the same for `notchling-agent`.
   - `sudo mkdir -p /Users/Shared/notchling-checks /Users/Shared/notchling-cache`, `sudo chown sondoan:notchling-checks` on both, `sudo chmod 2770 /Users/Shared/notchling-checks`, `sudo chmod 2750 /Users/Shared/notchling-cache`.
   - `chmod 700 /Users/sondoan` (D21).
   - Toolchains, as the agent, before the firewall: `sudo -u notchling-agent -H /bin/zsh -c 'curl --proto =https -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain 1.99.1 --component clippy,rustfmt'`, then `cargo install --locked cargo-deny` the same way. Install Flutter only if he wants phone items checked on m1 (D19).
   - After lane 3 merges, from that main: `sudo mkdir -p /opt/notchling/runner`, then `sudo install -o root -g wheel -m 0755 tools/agents/notchling-check tools/agents/check_runner.py /opt/notchling/runner/`.
   - `sudo visudo -f /etc/sudoers.d/notchling-check` with two lines: `Defaults!/opt/notchling/runner/notchling-check env_reset,!setenv` and `sondoan ALL=(notchling-agent) NOPASSWD: /opt/notchling/runner/notchling-check *`.
   - The firewall (D4): the anchor and boot steps in `runner-setup.md` (`block drop out quick on ! lo0 user notchling-agent`, loaded at boot by a LaunchDaemon that runs `pfctl -E -f /etc/pf.conf`). Check: `sudo -u notchling-agent curl -sI https://github.com` fails.

## PF anchor

Save this rule in `/etc/pf.anchors/dev.notchling.runner`.

```pf
block drop out quick on ! lo0 user notchling-agent
```

In `/etc/pf.conf`, insert these lines immediately before the filter anchor `anchor "com.apple/*"`, keeping the existing system rules.

```pf
anchor "dev.notchling.runner"
load anchor "dev.notchling.runner" from "/etc/pf.anchors/dev.notchling.runner"
```

## LaunchDaemon

Save this file as `/Library/LaunchDaemons/dev.notchling.runner-pf.plist`. It enables PF and loads the configuration when the system loads the job at boot.

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>dev.notchling.runner-pf</string>
    <key>ProgramArguments</key>
    <array>
        <string>/sbin/pfctl</string>
        <string>-E</string>
        <string>-f</string>
        <string>/etc/pf.conf</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
</dict>
</plist>
```

Set ownership and permissions, check the configuration, then load the job.

```sh
sudo chown root:wheel /etc/pf.anchors/dev.notchling.runner /Library/LaunchDaemons/dev.notchling.runner-pf.plist
sudo chmod 0644 /etc/pf.anchors/dev.notchling.runner /Library/LaunchDaemons/dev.notchling.runner-pf.plist
sudo /sbin/pfctl -n -f /etc/pf.conf
/usr/bin/plutil -lint /Library/LaunchDaemons/dev.notchling.runner-pf.plist
sudo /bin/launchctl bootstrap system /Library/LaunchDaemons/dev.notchling.runner-pf.plist
```

After loading and again after reboot, use `sudo /sbin/pfctl -s info` to check that PF is enabled and
`sudo /sbin/pfctl -a dev.notchling.runner -sr` to check that the rule is loaded. Repeat the HTTPS
check from step 2. System DNS queries sent by `mDNSResponder` are outside the user rule.
