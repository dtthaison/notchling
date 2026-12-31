# Line of notchling diagnostics: the app's memory, CPU and Chat redraws. { $memory } and { $peak } are numbers of megabytes, like 120.5; { $cpu } is a percent, like 0.4; { $draws } is a number of redraws a second, like 1.2.
diagnostics-app = App: { $memory } MB in use, { $peak } MB at most, { $cpu }% CPU, Chat draws { $draws } times a second

# Line of notchling diagnostics when the app is not running or has not written its numbers for three minutes.
diagnostics-app-none = App: not running, or its numbers are out of date

# Line of notchling diagnostics: the daemon's memory and its CPU averaged since it started. { $memory } is a number of megabytes, like 60.2; { $cpu } is a percent, like 0.1.
diagnostics-daemon = Daemon: { $memory } MB in use, { $cpu }% CPU since it started

# Line of notchling diagnostics when the daemon's memory can't be read on this system.
diagnostics-daemon-unknown = Daemon: its memory can't be read on this system

# Line of notchling diagnostics: the size of the running app's program file. { $size } is a number of megabytes, like 24.1.
diagnostics-binary-app = App program: { $size } MB

# Line of notchling diagnostics: the size of the running daemon's program file. { $size } is a number of megabytes, like 18.3.
diagnostics-binary-daemon = Daemon program: { $size } MB

# Line of notchling diagnostics: one helper program that is running. { $name } is its short name, like embed; { $memory } is a number of megabytes, like 90.
diagnostics-helper = Helper { $name }: { $memory } MB

# Line of notchling diagnostics when no helper program is running.
diagnostics-helpers-none = No helper programs are running

# Line of notchling diagnostics: one cache or index kept on disk. { $name } is a path inside the data folder; { $size } is a number of megabytes, like 12.
diagnostics-cache = Cache { $name }: { $size } MB

# Line of notchling diagnostics: how many message keys the daemon's usage count holds now. { $keys } is a number, 0 when the count isn't loaded.
diagnostics-usage-keys = Usage count keys held: { $keys }

# Line of notchling diagnostics: how many delegation record files the daemon has parsed since it started. { $records } is a number.
diagnostics-records-parsed = Delegation records parsed: { $records }

# Line of notchling diagnostics --check when every budget that could be measured is kept.
diagnostics-check-ok = Within every budget that could be measured.

# Line of notchling diagnostics --check: one number over its budget. { $name } is the budget's name, like daemon_memory_mb; { $measured } and { $limit } are numbers in that budget's unit.
diagnostics-check-over = Over budget: { $name } is { $measured }, the budget is { $limit }

# Line of notchling diagnostics --check: a budget that was not checked. { $name } is the budget's name; { $why } is one of the four reasons below.
diagnostics-check-skipped = Not checked: { $name } ({ $why })

# Reason in the line above: the number comes from a benchmark, not from a running app.
diagnostics-check-why-bench = measured by the benchmark

# Reason in the line above: the app is not running, so it has no numbers.
diagnostics-check-why-no-app = the app is not running

# Reason in the line above: the number could not be read on this system.
diagnostics-check-why-unread = could not be read here

# Printed by notchling diagnostics --check when the budgets file can't be read or is not valid. { $why } says what is wrong.
diagnostics-budgets-bad = The budgets can't be used: { $why }

# Reason in the line above: the app age decides which of the two app memory budgets applies, and this is the other one.
diagnostics-check-why-age = the other app memory budget applies at this age

# Reason in the check lines above: the idle, soak or cold start run that measures it has not written a result for this budget.
diagnostics-check-why-not-run = no run has measured it yet

# Printed by notchling perf check when no idle and soak results exist yet.
diagnostics-perf-none = No perf results yet: run tools/perf/soak.sh to measure idle, soak and cold start.

# Line of notchling perf check: the soak run's memory stopped growing.
diagnostics-perf-leveled = Soak: memory levels off.

# Line of notchling perf check: the soak run's memory kept growing to the end.
diagnostics-perf-growing = Soak: memory kept growing.

# Printed by notchling perf check when the --results file can't be used. { $why } says what is wrong.
diagnostics-perf-bad = The results can't be used: { $why }
