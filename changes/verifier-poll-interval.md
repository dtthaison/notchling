---
kind: feature
---
Settings has a new row, Check GitHub Every, for how often the Verifier looks at GitHub for new and changed issues (2 to 60 minutes, 5 by default), and `notchling settings set githubPollMinutes` changes it; a change applies at the next check without a restart. Resuming a project clears the Verifier's failed-post count only when the project was paused, and a forced poll reads the clock again for each repository.
