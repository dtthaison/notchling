bots-checks-publish-machine = The publishing machine cannot run checks.
bots-checks-no-machine = No machine can run these checks.
bots-checks-mark-fact = { $node } · { $kind } · { $on } · { $at_once } at once
# The place where a check ran, inside a line such as "full on this Mac, 4m 10s": the Mac Notchling runs on.
bots-checks-this-mac = this Mac
# Where the Builder's checks will run: a machine of the cluster that is marked for checks and free.
bots-checks-run-machine = Its checks run on a machine marked for checks
# Where the Builder's checks will run: no machine is marked and free, so they run on this Mac.
bots-checks-run-here = Its checks run on this Mac
# No machine is marked and free, and this Mac can't run the checks either. $tools: the programs it lacks, such as "cargo, git".
bots-checks-here-lacks = No machine can run these checks. Missing on this Mac: { $tools }
