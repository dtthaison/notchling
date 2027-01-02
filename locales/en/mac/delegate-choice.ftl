### Why a delegated job goes to one account and model and not to another, printed by "notchling delegate-models --for <role>" and its --explain flag.

# The reason an account and model are picked. { $usage } is the account and its limits, like "work@example.com: 5h 10%, week 40%"; { $why } is one of the reasons below.
delegate-choice-reason = { $usage }; { $why }

# Why a model is picked: no other one has room.
delegate-choice-why-only = the only one with room

# Why a model is picked: what is left of its week is lost before the others'. { $when } is a time of day, or a weekday and a time, like Fri 9:00 PM.
delegate-choice-why-resets = its week resets first, { $when }

# Why a model is picked over one whose week resets at the same time.
delegate-choice-why-cheaper = the lower price per finished job

# Why a model is picked over others that are equal in everything else.
delegate-choice-why-least-used = the least used

# Why a model is picked for a review.
delegate-choice-why-other-maker = from another provider than the writer

# Why a model of the tool that wrote the code is picked for its review: no other provider has room before the review has waited long enough.
delegate-choice-why-no-other-maker = no other provider has room in time

# Why a model is picked: the user marked it for this kind of job, and the others only stand in for it.
delegate-choice-why-marked = marked for this kind of job

# Why a model is picked: how much the other accounts have used isn't known.
delegate-choice-why-known = its use is known

# Why a model is picked: the other one is on the account the person chats with.
delegate-choice-why-spares-main = leaves your main account alone

# Why a model is picked for an urgent job when no account has room to spare. { $percent } is a number of percent, like 3.
delegate-choice-why-borrowed = urgent, so it takes { $percent }% of the week kept for reviews and images

# Why a model is picked for an urgent job when only room kept for the person's own chat is left. { $percent } is a number of percent, like 3.
delegate-choice-why-borrowed-chat = urgent, so it takes { $percent }% of the room kept for your own chat

# Why a model is picked for an urgent job when it needs both kinds of kept room. { $percent } and { $chat } are numbers of percent, like 3.
delegate-choice-why-borrowed-both = urgent, so it takes { $percent }% of the week kept for reviews and images and { $chat }% of the room kept for your own chat

# Added to a reason when the time is known at which it ends. { $reason } is a reason below; { $when } is a time of day, or a weekday and a time.
delegate-choice-until = { $reason }, resets { $when }

# Why a model isn't picked: it could do the job, but another one goes first.
delegate-choice-fits = has room, but another goes first

# Why a model isn't picked.
delegate-choice-cannot-do = can't do this kind of job

# Why a model isn't picked for a review.
delegate-choice-wrote-it = wrote the code

# Why a model isn't picked for a review: only the tool that wrote the code is known, not the model.
delegate-choice-may-have-written = may have written the code

# Why an account isn't picked.
delegate-choice-off = is turned off for delegated work

# Why an account isn't picked.
delegate-choice-signed-out = is signed out

# Why an account isn't picked.
delegate-choice-limit-hit = is at its limit

# Why an account isn't picked. { $percent } is a number of percent, like 85.
delegate-choice-full = is past { $percent }%

# Why an account isn't picked. { $percent } is a number of percent, like 70.
delegate-choice-busy = runs a job and is past { $percent }%

# Why an account isn't picked.
delegate-choice-crowded = runs as many jobs as it may

# Why an account isn't picked for a bot's job.
delegate-choice-not-known = its use isn't known

# Why an account isn't picked: the plan is too small for this kind of job.
delegate-choice-too-big = the job is larger than its whole limit

# Why an account isn't picked.
delegate-choice-session-short = has too little left of its 5 hours

# Why an account isn't picked.
delegate-choice-week-short = has too little left of its week

# Why an account isn't picked: what is left of its limit is set aside. { $needed } and { $chat } are numbers of percent.
delegate-choice-kept = keeps { $needed }% for reviews and images and { $chat }% for your own chat

# Said when no account has room for a job now. { $role } is a kind of job, like code; { $when } is a time of day, or a weekday and a time.
delegate-choice-wait = no room for { $role } now; try again { $when }

# Said when no account has room for a job and no time is known at which one gets room. { $role } is a kind of job, like code.
delegate-choice-wait-unknown = no room for { $role } now, and it isn't known when there will be

# Added when no account has room to spare for a job that isn't urgent, but an urgent one could start now. --urgent is typed as it is.
delegate-choice-urgent-hint = if it can't wait, --urgent lets it use the room kept for other work

# The same for a review that only the tool that wrote the code has room for now. --urgent is typed as it is.
delegate-choice-urgent-hint-writer = if it can't wait, --urgent lets the tool that wrote the code review it

# Added when no account has room for a job now. --waiting-since is typed as it is; { $since } is the number that goes with it, like 1798000000.
delegate-choice-waiting-since = when you ask again for this job, add --waiting-since { $since }

# The same when the job may use kept room later. --waiting-since is typed as it is; { $since } is the number that goes with it, like 1798000000; { $when } is a time of day, or a weekday and a time.
delegate-choice-waiting-since-urgent = when you ask again for this job, add --waiting-since { $since }; from { $when } on it counts as urgent by itself

# A sentence after one that says when to run the job again. --waiting-since is typed as it is; { $since } is the number that goes with it, like 1798000000.
delegate-choice-claim-waiting-since = When you ask again for this job, add --waiting-since { $since }.

# Refusal when a bot names a Claude account that has no room for its job. { $account } is the account's email.
delegate-choice-bot-no-room = { $account } has no room for a bot now: it hit a limit, what is left is kept for your own chat, reviews and images, a running job has to end first, or its use isn't known.

# Refusal when a job names an account that has no room for it. { $account } is the account's email.
delegate-choice-login-no-room = { $account } has no room for this job now.

# Said with that refusal to the bot.
delegate-choice-bot-no-room-ask = Run the job again later.

# Said with the refusal, to an agent whose delegated Claude job was refused because every account with room already runs as many jobs as it takes.
delegate-choice-busy-ask = Run the job again when a running job ends.

# Said when a job was refused because other jobs were choosing an account all the time it was allowed to wait. Nothing was started.
delegate-choice-no-turn = other jobs were still choosing an account when this job's time ran out, so it didn't start; run it again

# Said when a job was refused because the file that lets one job at a time choose an account can't be opened. Nothing was started.
delegate-choice-turn-closed = Notchling couldn't open the lock that lets one job at a time choose an account, so this job didn't start; check that its data folder can be written to

# Said at the end of a job that stopped and could only have gone on with an account that another job is using.
delegate-choice-logins-taken = other jobs use every account this job could go on with, so it ended here; run it again when a running job ends

# Said when the value of --waiting-since isn't a time. --waiting-since is typed as it is; { $given } is what was typed.
delegate-choice-waiting-since-wrong = --waiting-since takes the number a refusal named, not "{ $given }"

# Said when no account has room for a job until a running job ends. { $role } is a kind of job, like code.
delegate-choice-wait-job = no room for { $role } now; try again when a running job ends

# Said when a role takes two models and only one has room. { $role } is a kind of job, like review-secrets.
delegate-choice-no-second = no second model for { $role } has room

# The heading of the list of every account and model that was looked at. { $role } is a kind of job, like code.
delegate-choice-candidates = Looked at for { $role }:

# The heading of the same list while the new way of choosing is only shown, not used. { $role } is a kind of job, like code.
delegate-choice-candidates-only-shown = Looked at for { $role } by the new choice, which isn't in use yet:

# One line of the list. { $what } is a tool, model and effort; { $who } is an account; { $reason } is a reason.
delegate-choice-candidate = { $what } on { $who }: { $reason }

# The same line for a tool whose accounts aren't known.
delegate-choice-candidate-alone = { $what }: { $reason }

# The reason in the list for the one that is picked. { $why } is why.
delegate-choice-taken = picked, { $why }

# Printed when --written-by names something else than a tool. { $given } is what was typed.
delegate-choice-writer-unknown = --written-by takes a tool, or a tool and its model like codex:gpt-6-sol, not { $given }
