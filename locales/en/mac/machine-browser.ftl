### Standalone Machines window

machine-browser-all = All Machines
machine-browser-needs-action = Needs Action
machine-browser-updates = Updates
machine-browser-tool-updates = Tool Versions
machine-browser-not-joined = Not Joined
machine-browser-organizations = Organizations
machine-browser-jobs = Jobs
machine-browser-workers = Worker Jobs
machine-browser-ready = Ready to Merge
machine-browser-needs-you = Needs You
machine-browser-stuck = Stuck
machine-browser-search = Search machines and jobs…
machine-browser-empty = No matches. Try another filter or search.
machine-browser-pick = Select a row to see its details.
machine-browser-reset = Show All Machines
machine-browser-pending = Pending
machine-browser-unknown = Unknown
machine-browser-registered = Registered
machine-browser-overview = Overview
machine-browser-capabilities = Capabilities
machine-browser-administration = Administration
machine-browser-tools = Tools
machine-browser-setup = Setup
machine-browser-secrets = Secrets
machine-browser-activity = Activity
machine-browser-running = Running
machine-browser-more = More
machine-browser-sort-ascending = Sorted A to Z
machine-browser-sort-descending = Sorted Z to A
machine-browser-refresh = Refresh
machine-browser-add = Add Machine…
machine-browser-remove = Remove…
machine-browser-check = Check
machine-browser-set-up-all = Set Up All
machine-browser-name = { $name } · { $state }
machine-browser-issue = { $repo } #{ $number }
machine-browser-results = { $count ->
    [one] One result
   *[other] { $count } results
    }
# A worker that runs the sd command overnight; "sd" stays as written.
machine-browser-sd-worker = sd worker
machine-browser-edit = Edit…
machine-browser-add-job = Add sd worker job…
machine-browser-running-step = Running { $step }…
# How admin steps reach the machine: sudo as the login user, or ssh as root.
machine-browser-admin-sudo = sudo as { $user }
machine-browser-admin-root = root over SSH
machine-browser-admin-root-warning = Admin steps run as root over SSH on { $host }.
machine-browser-set-up = Set up
machine-browser-hide = Hide
machine-browser-how-to = How to…
machine-browser-send-again = Send again
machine-browser-renew = Renew…
machine-browser-log = { $count ->
    [one] Log (one line)
   *[other] Log ({ $count } lines)
    }
machine-browser-remove-title = Remove { $name } from Notchling?
machine-browser-remove-button = Remove
# $issue is a repository and issue number, like me/app #42.
machine-browser-close-title = Close { $issue } as not planned?
machine-browser-close-button = Close the issue
machine-browser-drop-title = Drop { $issue }?
machine-browser-drop-message = This closes the issue as not planned.
machine-browser-drop-button = Drop it
machine-browser-closed = Closed
machine-browser-dropped = Dropped
machine-browser-check-again = Check again
machine-browser-dismiss = Dismiss
machine-browser-rename = Rename
machine-browser-not-saved = What the checks found was not saved: machines.json can't be written.
machine-browser-empty-title = No machines yet
machine-browser-empty-body = Machines are the Macs and servers that do Notchling's overnight jobs. Add one by its Tailscale name; Notchling checks it and lists what it still needs.
machine-browser-kinds = Kinds
# $machine is the machine the job runs on.
machine-browser-job-on = on { $machine }
