---
kind: fix
---
Notchling's background service no longer stops answering while it still runs. On a busy Mac, macOS could leave its connection in a state in which every new request was closed at once, so replies couldn't be sent until the service was restarted. The links to your phone and to your other machines could break the same way. If the service still loses its connections, it now restarts itself within seconds, the line under the reply box says so, and the text you typed stays. When the service is only slow to answer, the line says that instead, and you can still reply.
