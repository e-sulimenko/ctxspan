# Glossary — graph-ai

Glossary of project terms. Elsewhere in the documentation we use these formulations where possible.

| Term | Meaning |
|------|---------|
| **Knowledge graph** | A "nodes + edges" structure about the code and the system: functions, tables, queues, env vars and the relations between them |
| **Node** | A single entity in the graph: a function, file, table, queue, React component, etc. |
| **Edge** | A relation between nodes: "calls", "reads from a table", "publishes to a queue" |
| **Indexing** | Scanning the repository and building/updating the graph |
| **Extractor** | A module that pulls nodes and edges out of code or configs (for example, Axum routes) |
| **MCP** | Model Context Protocol — the protocol through which Cursor and other agents call external tools |
| **Agent** | The LLM in Cursor/Claude that asks questions and reads code |
| **Callers / callees** | Who calls a function / whom it calls |
| **References** | Every place a symbol is mentioned (not just calls) |
| **Blast radius** | What may be affected by a change to a node (column, env var, topic) |
| **Confidence** | A number 0.0–1.0: how reliably we established the edge |
| **Provenance** | Where an edge came from: file, line, extractor name |
| **Advisory mode** | "Hint" mode: the tool does not guarantee completeness and never says "safe" |
| **Partial** | The "answer is incomplete" flag (cut by a limit or with gaps) |
| **Golden graph** | A reference graph for tests: a known set of nodes and edges to compare results against |
| **Demo repo** | A small example project in the graph-ai repository for demos and tests |
| **Vertical slice** | A narrow end-to-end scenario through the whole stack: HTTP → code → DB → queue |
| **Plugin** | A separate crate with support for a language or framework |
| **IR** | Intermediate Representation — a single internal graph representation independent of language |
| **Incremental indexing** | Recomputing only changed files (by content hash) |
| **Dogfooding** | Using your own tool on your own projects in everyday work |
| **Monorepo** | A single git repository with several packages/services |
| **RAG** | Retrieval-Augmented Generation — embeddings search + model answer; graph-ai complements, it does not replace |

## Message queues

| Term | Kafka | RabbitMQ |
|------|-------|----------|
| Delivery channel | **Topic** | **Exchange** + **Queue** |
| Producer | Writes to a topic | Publishes to an exchange |
| Consumer | Reads from a topic (group) | Reads from a queue |
| Routing | Partitions, message key | Routing key, bindings |

In the graph-ai graph, RabbitMQ needs separate nodes: exchange, queue, binding — do not collapse everything into a single "Queue".
