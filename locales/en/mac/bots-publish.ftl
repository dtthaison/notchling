bots-publish-proof = ## Proof
# Which tests a check ran on the own machine, in a pull request's text and under a check's result line. $count is the number of crates.
bots-publish-part = { $count ->
    [one] The tests of 1 crate ran here. The other tests did not run here.
   *[other] The tests of { $count } crates ran here. The other tests did not run here.
}
# The same place, when the change touches no crate.
bots-publish-part-none = No crate's tests ran here.
# Added after one of the two lines above when a change can affect every crate, like one of the lock file.
bots-publish-part-wide = This change can affect every crate.
# In a pull request's text and a review's list of checks: tests that also fail without the change. They may fail for another reason there. $count is how many, $names is a list of at most ten test names.
bots-publish-excused = { $count ->
    [one] 1 test also fails without this change, so it did not count: { $names }.
   *[other] { $count } tests also fail without this change, so they did not count: { $names }.
}
# The same place: tests that failed, then passed when they ran again on their own. $count is how many, $names is a list of at most ten test names.
bots-publish-again = { $count ->
    [one] 1 test failed once and passed when run again: { $names }.
   *[other] { $count } tests failed once and passed when run again: { $names }.
}
bots-publish-summary = ## Writer summary
bots-publish-issue = Review this proposal
bots-publish-error = The publisher could not finish this action.
bots-publish-identity = Notchling publisher
bots-publish-probe-title = Notchling publisher probe
bots-publish-probe-file = Publisher probe.
bots-publish-probe-comment = The publisher probe started.
bots-publish-probe-updated = The publisher probe updated this comment.
