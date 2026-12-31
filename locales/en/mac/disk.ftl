# Refusal of a delegated job that may edit files when the disk of its folder is almost full. Fixed text with no values.
disk-write-refused = The disk is almost full, so the job didn't start.

# Printed with the refusal above. { $free } and { $need } are numbers of gigabytes, like 12; { $folder } is a path.
disk-write-refused-detail = Only { $free } GB free on the disk of { $folder }; jobs that edit files need { $need } GB. Free some space, then try again.

# Title of the Inbox warning when the data disk is almost full.
disk-low-title = Disk Almost Full

# Body of the Inbox warning when the data disk is almost full. { $free } and { $total } are numbers of gigabytes, like 12 and 500; { $warn } is the warning threshold in gigabytes.
disk-low-body = { $free } GB free of { $total } GB, under { $warn } GB. Builds and agents stop when the disk is full; free some space.

# Line of notchling disk status: free space. { $free } and { $total } are numbers of gigabytes; { $path } is a path.
disk-status-free = Free: { $free } GB of { $total } GB on the disk of { $path }

# Line of notchling disk status: the free space a delegated job that may edit files needs to start. { $need } is a number of gigabytes.
disk-status-write = Jobs that edit files start above { $need } GB

# Line of notchling disk status: the free space under which the Inbox warns. { $warn } is a number of gigabytes.
disk-status-warn = The Inbox warns under { $warn } GB

# Printed by notchling disk status when the free space can't be read.
disk-status-unknown = Free space can't be read on this system.

# Inbox card title: an agent asks to delete the build folders of jobs that are over. $who is the agent.
disk-clean-title = { $who } asks to delete old build folders

# Inbox card text for the request above.
disk-clean-detail = These build folders were made for delegated jobs whose work is merged or whose folder is gone. Deleting them frees the space; a job that builds again makes a new one.

# One line of the request above, and of notchling disk clean. $size is gigabytes with one decimal, like 3.4; $folder is a path; $why is one of the reasons below.
disk-clean-line = { $size } GB { $folder } ({ $why })

# Reason a build folder can be deleted: the worktree it was made for no longer exists.
disk-clean-why-gone = its worktree is gone

# Reason a build folder can be deleted: the branch of its worktree is merged. $branch is the branch name.
disk-clean-why-merged = { $branch } is merged

# Reason a build folder stays: its branch is not merged yet. $branch is the branch name.
disk-clean-why-open = { $branch } is not merged

# Reason a build folder stays: a delegated job is still using it.
disk-clean-why-running = a job is using it

# Reason a build folder stays: its branch can't be told.
disk-clean-why-unknown = its branch is unknown

# Printed by notchling disk clean when no build folder was recorded.
disk-clean-none = No build folders recorded.

# Printed by notchling disk clean when folders are listed but none can go yet.
disk-clean-nothing = None of these can be deleted yet.

# Shown on an Inbox card when its Clean button finds no build folder that can go.
disk-clean-nothing-now = No build folder can be deleted right now.

# Printed by notchling disk clean after the folders were deleted. $count is a number; $size is gigabytes with one decimal.
disk-clean-done = Deleted { $count } build folders and freed { $size } GB.

# Printed by notchling disk clean when it asks. $size is gigabytes with one decimal.
disk-clean-asked = Asked to delete build folders ({ $size } GB). Answer the card in Notchling.

# Printed by notchling disk clean --dry-run. $size is gigabytes with one decimal.
disk-clean-would = Would delete build folders ({ $size } GB).

# Added to the Inbox warning: the biggest build folders. $list is the folders with their sizes.
disk-low-biggest = Biggest build folders: { $list }.

# Button on the Inbox cards about a full disk: delete old build folders.
disk-action-clean = Clean

# Button on the Inbox card about paused jobs: let them go on.
disk-action-resume = Resume

# Title of the Inbox card when jobs were paused because the disk is almost full.
disk-paused-title = Jobs Paused: Disk Almost Full

# Body of the Inbox card above. { $free } and { $pause } are numbers of gigabytes, like 8 and 10.
disk-paused-body = Jobs that edit files wait: { $free } GB free, under { $pause } GB. Clean some space and they go on by themselves, or press Resume.

# Printed by notchling disk status: the free space under which running jobs that edit files are paused. { $pause } is a number of gigabytes.
disk-status-pause = Running jobs that edit files pause under { $pause } GB

# Shown for a delegated job that may edit files and waits in line because the disk is too full. { $free } and { $need } are numbers of gigabytes, like 12 and 40.
disk-waiting-space = waiting for disk: { $free } GB free, needs { $need } GB

# Shown for a delegated job that waits in line because every build folder is in use. { $count } and { $cap } are numbers, like 5.
disk-waiting-folders = waiting for a build folder: { $count } in use, at most { $cap }

# Refusal of a delegated job that waited for a build folder until its deadline. Fixed text with no values.
disk-folders-refused = Every build folder stayed in use, so the job didn't start.

# Printed with the refusal above. { $count } and { $cap } are numbers, like 5.
disk-folders-refused-detail = { $count } build folders are in use and the limit is { $cap }; none belongs to a finished or merged job. Finish a job or clean the folders, then try again.

# Printed by notchling disk status: how many build folders may exist at once. { $cap } is a number.
disk-status-folders = At most { $cap } build folders exist at once
