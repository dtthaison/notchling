## `cost_ops.rs`

E8c in the daemon: `cost.summary`, the token cost over the transcripts. Agent tier, read only,
not switched: it reads transcripts and nothing else (and the account log, for the CLI's
account), and writes only the daemon's own cache.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `cost.summary` | agent | `{range?: "7" or "30" or "all"}` (30 by default; the numbers 7 and 30 too) | see below |

```json
{"range": "30", "scanned": 1794150245.0, "scanning": false,
 "summary": {"days": [{"day": "2026-11-08", "cost": 1.5}], "today": 1.5, "week": 9.0, "month": 31.0,
            "models": [{"name": "Opus 5.5", "cost": 30.0}],
            "model_detail": [{"name": "Opus 5.5", "cost": 30.0, "percent": 96.8, "input": 1.0,
                              "output": 2.0, "cache_read": 3.0, "cache_write": 4.0}],
            "projects": [{"name": "notchling", "cost": 20.0}],
            "accounts": [{"id": "uuid:uuid", "cost": 25.0}],
            "channels": [{"name": "Claude Code", "cost": 30.0}],
            "channel_tokens": {"Claude Code": 123456.0},
            "unpriced": ["claude-new-9"], "borrowed": ["claude-fable-5-3"]},
 "by_account": {"uuid:uuid": {...same as summary...}}}
```

- Costs are dollars at API list prices. `week` and `today` are the same in every range;
  `month` is the range's total.
- The reply is what the last scan published. A scan starts on a thread when a request finds the
  last one 20 s old or none; `scanned` is when the last finished one began (`null` before the
  first) and `scanning` says one is running, so a client asks again a moment later.
- Prices come from the daemon's one catalog ([`crate::catalog_ops::CatalogService`]: the
  built-in data, with the override file `catalog.json` beside the socket laid over it).
  `unpriced` lists the models in the range that have no price: their tokens are counted and
  their dollars are 0, and the daemon logs each such id once per run ([`UnpricedLog`]).
  `borrowed` lists those newer than any the catalog knows, priced as the newest of their
  family. Both are sorted ids, once each.
- The lists are cut to 50 rows, and `by_account` is left out if the reply would pass 700 KB
  (a line is at most 1 MiB).
