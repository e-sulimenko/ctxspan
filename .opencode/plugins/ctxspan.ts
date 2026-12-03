// OpenCode plugin: before each model call, run `ctxspan span` and append the
// package to the system prompt. Empty span stdout adds nothing.
// A missing binary, a missing graph, or a non-zero exit becomes one system line
// and a stderr note, so OpenCode does not look like it never called ctxspan.
//
// OpenCode 2: `id` + `setup` (`prompt`, `context`, `compaction`).
// OpenCode 1.18.29+: `server()` (`chat.message`, system transform, compacting).
// Install: `ctxspan setup` writes this file to ~/.config/opencode/plugins/ctxspan.ts
// with DEFAULT_BIN set to the absolute binary. Overrides: CTXSPAN_BIN,
// CTXSPAN_SPAN_BUDGET, CTXSPAN_SPAN_TIMEOUT_MS, or plugin options bin / budget / timeoutMs.

import { spawn } from "node:child_process"

const HEADER = "ctxspan graph slice."
const DEFAULT_BIN = "ctxspan"
const MAX_CACHE = 32
const MAX_STDOUT = 64 * 1024

export type SpanOutcome =
  | { kind: "package"; text: string }
  | { kind: "empty" }
  | { kind: "error"; text: string }

export type RunSpan = (
  bin: string,
  text: string,
  cwd: string,
  budget: number,
  timeoutMs: number,
) => Promise<SpanOutcome>

type SystemPart = { type: "text"; text: string }

type SessionEvent = {
  sessionID?: string
  prompt?: { text?: string }
  messages?: unknown
  system?: SystemPart[]
}

type V1ChatInput = { sessionID?: string }
type V1ChatOutput = { message?: unknown; parts?: unknown }
type V1SystemOutput = { system?: string[] }
type V1CompactOutput = { context?: string[] }

export function latestUserText(messages: unknown): string {
  if (!Array.isArray(messages)) return ""
  for (let i = messages.length - 1; i >= 0; i--) {
    const text = textOf(messages[i])
    if (text.trim()) return text
  }
  return ""
}

export function systemText(outcome: SpanOutcome): string | null {
  if (outcome.kind === "empty") return null
  if (outcome.kind === "error") {
    const line = outcome.text.trim().split("\n").filter(Boolean).pop() ?? "ctxspan span failed"
    return `${HEADER} ${line}`
  }
  const body = outcome.text.trim()
  if (!body) return null
  return `${HEADER} Static analysis only; missing edges are possible.\n${body}`
}

export function runSpan(
  bin: string,
  text: string,
  cwd: string,
  budget: number,
  timeoutMs: number,
): Promise<SpanOutcome> {
  return new Promise((resolve) => {
    let settled = false
    const finish = (value: SpanOutcome) => {
      if (settled) return
      settled = true
      clearTimeout(timer)
      resolve(value)
    }

    const child = spawn(bin, ["span", "--text", text, "--budget", String(budget)], {
      cwd,
      stdio: ["ignore", "pipe", "pipe"],
    })
    let out = ""
    let err = ""
    let overflow = false
    const timer = setTimeout(() => {
      child.kill()
      finish({ kind: "error", text: "ctxspan span timed out" })
    }, timeoutMs)

    child.stdout.setEncoding("utf8")
    child.stdout.on("data", (chunk: string) => {
      out += chunk
      if (out.length > MAX_STDOUT) {
        overflow = true
        child.kill()
      }
    })
    child.stderr.setEncoding("utf8")
    child.stderr.on("data", (chunk: string) => {
      if (err.length < 2000) err += chunk
    })
    child.on("error", () => finish({ kind: "error", text: "ctxspan was not found. Run: ctxspan setup" }))
    child.on("close", (code) => {
      if (overflow) {
        finish({ kind: "error", text: "ctxspan span output was too large and was dropped" })
        return
      }
      if (code === 0) {
        const body = out.trim()
        finish(body ? { kind: "package", text: body } : { kind: "empty" })
        return
      }
      const line = err.trim().split("\n").filter(Boolean).pop()
      finish({ kind: "error", text: line || "ctxspan span failed" })
    })
  })
}

export function createPlugin(deps?: { run?: RunSpan }) {
  const run = deps?.run ?? runSpan
  const values = new Map<string, SpanOutcome>()
  const order: string[] = []
  const inflight = new Map<string, Promise<SpanOutcome>>()
  const lastBySession = new Map<string, string>()
  const reported = new Set<string>()

  function report(text: string) {
    if (reported.has(text)) return
    reported.add(text)
    console.error(`ctxspan: ${text}`)
  }

  function remember(key: string, outcome: SpanOutcome) {
    if (!values.has(key)) {
      order.push(key)
      while (order.length > MAX_CACHE) {
        const old = order.shift()
        if (old) values.delete(old)
      }
    }
    values.set(key, outcome)
  }

  async function packageFor(
    sessionID: string,
    text: string,
    cwd: string,
    bin: string,
    budget: number,
    timeoutMs: number,
  ): Promise<SpanOutcome> {
    const trimmed = text.trim()
    if (!trimmed) return { kind: "empty" }
    const key = `${sessionID}\0${trimmed}`
    const cached = values.get(key)
    if (cached !== undefined) return cached
    const pending = inflight.get(key)
    if (pending) return pending
    const job = run(bin, trimmed, cwd, budget, timeoutMs)
      .then((outcome) => {
        if (outcome.kind !== "error") remember(key, outcome)
        inflight.delete(key)
        return outcome
      })
      .catch(() => {
        inflight.delete(key)
        return { kind: "error", text: "ctxspan span failed" } as SpanOutcome
      })
    inflight.set(key, job)
    return job
  }

  async function sliceFor(sessionID: string, text: string, cwd: string, options: unknown): Promise<string | null> {
    const trimmed = text.trim()
    if (!trimmed) return null
    lastBySession.set(sessionID, trimmed)
    const cfg = settings(options)
    try {
      const outcome = await packageFor(sessionID, trimmed, cwd, cfg.bin, cfg.budget, cfg.timeoutMs)
      if (outcome.kind === "error") report(outcome.text)
      return systemText(outcome)
    } catch {
      return systemText({ kind: "error", text: "ctxspan span failed" })
    }
  }

  return {
    id: "ctxspan",
    async setup(ctx: {
      location?: { directory?: string }
      options?: unknown
      session: {
        hook: (name: string, cb: (event: SessionEvent) => Promise<void> | void) => Promise<unknown>
      }
    }) {
      const cwdOf = () => ctx.location?.directory || process.cwd()

      await ctx.session.hook("prompt", async (event) => {
        const text = event.prompt?.text ?? ""
        if (!text.trim()) return
        await sliceFor(event.sessionID ?? "default", text, cwdOf(), ctx.options)
      })

      await ctx.session.hook("context", async (event) => {
        await pushV2(event, cwdOf(), ctx.options)
      })

      await ctx.session.hook("compaction", async (event) => {
        await pushV2(event, cwdOf(), ctx.options)
      })
    },

    async server(input?: { directory?: string; options?: unknown }) {
      const cwd = input?.directory || process.cwd()
      const options = input?.options
      return {
        "chat.message": async (hookInput: V1ChatInput, output: V1ChatOutput) => {
          const text = textOf(output.parts) || textOf(output.message)
          if (!text.trim()) return
          await sliceFor(hookInput.sessionID ?? "default", text, cwd, options)
        },
        "experimental.chat.system.transform": async (hookInput: V1ChatInput, output: V1SystemOutput) => {
          const sessionID = hookInput.sessionID ?? "default"
          const text = lastBySession.get(sessionID)
          if (!text) return
          const slice = await sliceFor(sessionID, text, cwd, options)
          pushString(output.system, slice)
        },
        "experimental.session.compacting": async (hookInput: V1ChatInput, output: V1CompactOutput) => {
          const sessionID = hookInput.sessionID ?? "default"
          const text = lastBySession.get(sessionID)
          if (!text) return
          const slice = await sliceFor(sessionID, text, cwd, options)
          pushString(output.context, slice)
        },
      }
    },
  }

  async function pushV2(
    event: SessionEvent,
    cwd: string,
    options: unknown,
  ): Promise<void> {
    const text = event.prompt?.text?.trim() ? event.prompt.text : latestUserText(event.messages)
    if (!text.trim()) return
    const slice = await sliceFor(event.sessionID ?? "default", text, cwd, options)
    pushPart(event.system, slice)
  }
}

function pushPart(system: SystemPart[] | undefined, slice: string | null) {
  if (!slice || !Array.isArray(system)) return
  if (system.some((part) => part?.text?.startsWith(HEADER))) return
  system.push({ type: "text", text: slice })
}

function pushString(target: string[] | undefined, slice: string | null) {
  if (!slice || !Array.isArray(target)) return
  if (target.some((part) => part.startsWith(HEADER))) return
  target.push(slice)
}

function textOf(value: unknown): string {
  if (typeof value === "string") return value
  if (!value || typeof value !== "object") return ""
  if (Array.isArray(value)) {
    return value
      .map((part) => textOf(part))
      .filter((part) => part.trim())
      .join("\n")
  }
  const record = value as { type?: string; text?: string; content?: unknown; parts?: unknown; role?: string }
  if (record.role && record.role !== "user") return ""
  if (record.type === "text" && typeof record.text === "string") return record.text
  if (typeof record.text === "string" && !record.type) return record.text
  const content = textOf(record.content)
  if (content.trim()) return content
  return textOf(record.parts)
}

function settings(options: unknown): { bin: string; budget: number; timeoutMs: number } {
  const record = options && typeof options === "object" ? (options as Record<string, unknown>) : {}
  return {
    bin: asString(record.bin) || process.env.CTXSPAN_BIN || DEFAULT_BIN,
    budget: clamp(asNumber(record.budget) ?? asNumber(process.env.CTXSPAN_SPAN_BUDGET), 1, 200, 40),
    timeoutMs: clamp(
      asNumber(record.timeoutMs) ?? asNumber(process.env.CTXSPAN_SPAN_TIMEOUT_MS),
      100,
      60_000,
      8_000,
    ),
  }
}

function asString(value: unknown): string {
  return typeof value === "string" && value.trim() ? value : ""
}

function asNumber(value: unknown): number | undefined {
  if (typeof value === "number" && Number.isFinite(value)) return value
  if (typeof value === "string" && value.trim()) {
    const parsed = Number(value)
    if (Number.isFinite(parsed)) return parsed
  }
  return undefined
}

function clamp(value: number | undefined, min: number, max: number, fallback: number): number {
  if (value === undefined || value < min || value > max) return fallback
  return Math.floor(value)
}

export default createPlugin()
