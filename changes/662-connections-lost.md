---
kind: fix
---
Notchling's background service no longer stops answering while it still runs. On a busy Mac, macOS could leave its connection in a state in which every new request was closed at once, so replies couldn't be sent until the service was restarted. If the service ever stops answering for another reason, it now restarts itself within seconds, the line under the reply box says so, and the text you typed stays.
