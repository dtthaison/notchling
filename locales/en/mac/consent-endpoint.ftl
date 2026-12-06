### The Inbox card that asks you to allow adding, changing or removing a Notchling Agent endpoint (a model server like Ollama or OpenRouter).
### The maintainer reviews every change to this file, in every language.

# What the request does: add an endpoint. $name is the endpoint's name; $url is its address; $key says how it signs in, from consent-endpoint-key-vault or consent-endpoint-key-none.
consent-endpoint-add = Add endpoint { $name } at { $url }: { $key }

# What the request does: change an endpoint. $name is the endpoint's name; $url is its address; $key says how it signs in, from consent-endpoint-key-vault or consent-endpoint-key-none.
consent-endpoint-update = Change endpoint { $name } to { $url }: { $key }

# What the request does: remove an endpoint. $name is the endpoint's name.
consent-endpoint-remove = Remove endpoint { $name }. A key Notchling saved for it is removed too.

# How an endpoint signs in: with a key saved in the Secret Vault. $entry is the Vault entry's name. Never the key itself.
consent-endpoint-key-vault = key from Vault entry { $entry }

# How an endpoint signs in: it needs no key, like a model on this Mac.
consent-endpoint-key-none = no key
