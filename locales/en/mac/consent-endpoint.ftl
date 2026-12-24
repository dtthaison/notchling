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

# What the request does: save an MCP server for Notchling's agent. $name is the server's name; $kind is "stdio" or "http"; $summary is what it runs or its address, with credentials hidden; $secrets names the Vault entries it uses, or "none". Never a secret value.
consent-endpoint-mcp-set = Save MCP server { $name } ({ $kind }): { $summary }. Vault entries: { $secrets }

# A second line under the request to save an MCP server, when the server gets its headers from a command. $command is that command, which runs on the user's computer, with credentials hidden. Never a secret value.
consent-endpoint-mcp-helper = For its headers it runs: { $command }

# What the request does: remove an MCP server from Notchling's agent. $name is the server's name.
consent-endpoint-mcp-remove = Remove MCP server { $name }.

# What the request does: add an MCP server to Claude Code for a project. $name is the server's name; $kind is "stdio", "http" or "sse"; $summary is what it runs or its address, with credentials hidden; $where is "local", "user" or "project" (this project only, all projects, or shared with the repo); $secrets names the Vault entries it uses, or "none". Never a secret value.
consent-endpoint-claude-mcp-add = Add MCP server { $name } ({ $kind }) to Claude Code: { $summary }. Kept in: { $where }. Vault entries: { $secrets }

# What the request does: remove an MCP server from Claude Code. $name is the server's name.
consent-endpoint-claude-mcp-remove = Remove MCP server { $name } from Claude Code.

# What the request does: open the browser so the user signs in to an MCP server of Claude Code. $name is the server's name.
consent-endpoint-claude-mcp-login = Sign in to MCP server { $name } in the browser.
