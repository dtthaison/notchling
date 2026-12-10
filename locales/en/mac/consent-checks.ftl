### The Inbox card that asks you to approve a project's check set on this Mac.
### The maintainer reviews every change to this file, in every language.

# What the request does: approve one check set so agents may run it. $set is the set's name, like fast; $project is the project folder; $steps lists each step as "id: command", separated by semicolons; $files lists the files whose bytes are hashed; $hash is the first 12 characters of the SHA-256 the approval is bound to.
consent-checks-approve = Approve the { $set } check set of { $project } on this Mac. Steps: { $steps }. Files hashed: { $files }. Approval holds only for SHA-256 { $hash }; any change to these files needs a new one.
