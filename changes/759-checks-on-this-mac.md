---
kind: feature
---
The Builder no longer needs a machine for its checks. When no machine marked for checks can take them, they run on this Mac: in the sandbox, without network, one at a time and on half the cores. They wait while less than 30 GB of disk or little memory is free. The Builder's page and `notchling bot show builder` say where its checks run. A test that fails the same way without the change no longer fails the check. Changes to the phone app still need a machine with Flutter.
