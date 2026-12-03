import assert from "node:assert/strict"
import { chmodSync, mkdtempSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import test from "node:test"

import {
  createPlugin,
  latestUserText,
  runSpan,
  systemText,
  type RunSpan,
} from "../../.opencode/plugins/ctxspan.ts"

test("latest user message is the one that is spanned", () => {
  const text = latestUserText([
    { role: "user", content: [{ type: "text", text: "first JWT_SECRET" }] },
    { role: "assistant", content: [{ type: "text", text: "ok" }] },
    { role: "user", content: [{ type: "text", text: "POST /api/users" }] },
  ])
  assert.equal(text, "POST /api/users")
})

test("blank span stdout does not become a system part", () => {
  assert.equal(systemText({ kind: "empty" }), null)
  assert.equal(systemText({ kind: "package", text: "  " }), null)
  const text = systemText({ kind: "package", text: '{"anchors":["JWT_SECRET"]}' })
  assert.ok(text?.startsWith("ctxspan graph slice."))
  assert.match(text ?? "", /JWT_SECRET/)
  const failure = systemText({ kind: "error", text: "no .ctxspan/graph.db" })
  assert.match(failure ?? "", /graph\.db/)
})

test("context and compaction append the package once", async () => {
  const calls: string[] = []
  const run: RunSpan = async (_bin, text) => {
    calls.push(text)
    return { kind: "package", text: `{"anchors":["${text}"]}` }
  }
  const plugin = createPlugin({ run })
  const hooks = new Map<string, (event: Record<string, unknown>) => Promise<void>>()
  await plugin.setup({
    location: { directory: "/repo" },
    options: { budget: 40 },
    session: {
      hook: async (name, cb) => {
        hooks.set(name, cb)
      },
    },
  })

  await hooks.get("prompt")?.({
    sessionID: "s1",
    prompt: { text: "rotate JWT_SECRET" },
  })
  assert.deepEqual(calls, ["rotate JWT_SECRET"])

  const system: { type: string; text: string }[] = []
  const messages = [{ role: "user", content: [{ type: "text", text: "rotate JWT_SECRET" }] }]
  await hooks.get("context")?.({ sessionID: "s1", messages, system })
  await hooks.get("context")?.({ sessionID: "s1", messages, system: [...system] })
  assert.deepEqual(calls, ["rotate JWT_SECRET"])
  assert.equal(system.length, 1)
  assert.equal(system[0].type, "text")
  assert.match(system[0].text, /JWT_SECRET/)

  const compactSystem: { type: string; text: string }[] = []
  await hooks.get("compaction")?.({ sessionID: "s1", messages, system: compactSystem })
  assert.equal(compactSystem.length, 1)
  assert.deepEqual(calls, ["rotate JWT_SECRET"])
})

test("prose with no package leaves system untouched", async () => {
  const plugin = createPlugin({
    run: async () => ({ kind: "empty" }),
  })
  const hooks = new Map<string, (event: Record<string, unknown>) => Promise<void>>()
  await plugin.setup({
    location: { directory: "/repo" },
    session: {
      hook: async (name, cb) => {
        hooks.set(name, cb)
      },
    },
  })
  const system: { type: string; text: string }[] = []
  await hooks.get("context")?.({
    sessionID: "s",
    messages: [{ role: "user", content: [{ type: "text", text: "почини логин" }] }],
    system,
  })
  assert.deepEqual(system, [])
})

test("v1 stores the message then appends a string to system and compaction", async () => {
  let calls = 0
  const plugin = createPlugin({
    run: async () => {
      calls += 1
      return { kind: "package", text: '{"anchors":["POST /api/users"]}' }
    },
  })
  const hooks = await plugin.server({ directory: "/repo" })
  await hooks["chat.message"](
    { sessionID: "s" },
    { parts: [{ type: "text", text: "who handles POST /api/users" }] },
  )
  const system: string[] = []
  await hooks["experimental.chat.system.transform"]({ sessionID: "s" }, { system })
  const context: string[] = []
  await hooks["experimental.session.compacting"]({ sessionID: "s" }, { context })
  assert.equal(calls, 1)
  assert.equal(system.length, 1)
  assert.match(system[0], /POST \/api\/users/)
  assert.equal(context.length, 1)
})

test("span subprocess returns stdout and surfaces a failed exit", async () => {
  const dir = mkdtempSync(join(tmpdir(), "ctxspan-plugin-"))
  const bin = join(dir, "ctxspan")
  writeFileSync(
    bin,
    `#!/bin/sh
if [ "$3" = "fail" ]; then echo "span failed" >&2; exit 1; fi
printf '%s' "$3"
`,
  )
  chmodSync(bin, 0o755)

  assert.deepEqual(await runSpan(bin, "JWT_SECRET", dir, 40, 2000), {
    kind: "package",
    text: "JWT_SECRET",
  })
  assert.deepEqual(await runSpan(bin, "", dir, 40, 2000), { kind: "empty" })
  const failed = await runSpan(bin, "fail", dir, 40, 2000)
  assert.equal(failed.kind, "error")
  if (failed.kind === "error") assert.match(failed.text, /span failed/)
  const missing = await runSpan(join(dir, "missing"), "JWT_SECRET", dir, 40, 2000)
  assert.equal(missing.kind, "error")
  if (missing.kind === "error") assert.match(missing.text, /ctxspan setup/)
})

test("span failure is appended and retried", async () => {
  let calls = 0
  const plugin = createPlugin({
    run: async () => {
      calls += 1
      return { kind: "error", text: "no .ctxspan/graph.db" }
    },
  })
  const hooks = new Map<string, (event: Record<string, unknown>) => Promise<void>>()
  await plugin.setup({
    location: { directory: "/repo" },
    session: {
      hook: async (name, cb) => {
        hooks.set(name, cb)
      },
    },
  })
  const messages = [{ role: "user", content: [{ type: "text", text: "JWT_SECRET" }] }]
  const first: { type: string; text: string }[] = []
  await hooks.get("context")?.({ sessionID: "s", messages, system: first })
  const second: { type: string; text: string }[] = []
  await hooks.get("context")?.({ sessionID: "s", messages, system: second })
  assert.equal(calls, 2)
  assert.equal(first.length, 1)
  assert.match(first[0].text, /graph\.db/)
  assert.equal(second.length, 1)
})
