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
