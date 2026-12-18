---
kind: feature
---
Two mistakes builders kept making are now checks in `guard lint`: writing a config file another tool owns without the private writer, which replaces a symlink and loses its private mode, and tests that cannot fail. Existing cases sit in the lint baseline, which only shrinks.
