import {
  IncompleteCaptureError, Screen, Semantic, SemanticLocator, Session, TermaError,
  type SemanticOptions, type SemanticState,
} from "./index.js"
import type {} from "vitest"

type MatcherResult = {
  pass: boolean
  message: () => string
}

type MatcherRegistry = {
  extend(matchers: typeof termaMatchers): void
}

type LocatorState = [state: SemanticState, options?: SemanticOptions]
type StateArgs = LocatorState | [control: string, state: SemanticState, options?: SemanticOptions]

function isLocatorState(args: StateArgs): args is LocatorState {
  return typeof args[1] !== "string"
}

export const termaMatchers = {
  async toHaveScreenText(received: unknown, expected: string): Promise<MatcherResult> {
    if (!(received instanceof Session) && !(received instanceof Screen)) {
      return {
        pass: false,
        message: () => "toHaveScreenText expects a Terma Session or Screen",
      }
    }
    const screen = received instanceof Session ? received.screen : received
    let actual: string
    let incomplete = ""
    try {
      actual = await screen.text()
    } catch (error) {
      if (!(error instanceof IncompleteCaptureError)) throw error
      actual = error.capture.text
      incomplete = `\nCapture was incomplete: ${error.capture.reason}.`
    }
    const pass = incomplete === "" && actual === expected
    let artifact = ""
    if (!pass && received instanceof Session && received.shouldWriteFailureArtifacts()) {
      const files = await received.writeArtifacts("screen-text")
      artifact = `\nArtifacts: ${files.directory}`
    }
    return {
      pass,
      message: () => pass
        ? "expected visible terminal screen not to equal the supplied text"
        : `expected visible terminal screen:\n${expected}\n\nreceived:\n${actual}${incomplete}${artifact}`,
    }
  },

  async toHaveSemanticState(
    this: unknown, received: unknown, ...args: StateArgs
  ): Promise<MatcherResult> {
    if (isLocatorState(args)) {
      if (!(received instanceof SemanticLocator)) {
        throw new TypeError("toHaveSemanticState(state, options?) expects a Terma SemanticLocator")
      }
      args = [received.control, ...args]
      received = received.session
    }
    if (!(received instanceof Session) && !(received instanceof Semantic)) {
      throw new TypeError("toHaveSemanticState(control, state, options?) expects a Terma Session or Semantic")
    }
    const [control, state, options] = args
    const semantic = received instanceof Session ? received.semantic : received
    const negated = (this as { isNot?: boolean } | undefined)?.isNot === true
    let mismatch: string | undefined
    try {
      await semantic.assert(control, state, options)
    } catch (error) {
      // Invalid observations and stale identities must also fail under `.not`.
      if (!(error instanceof TermaError) || error.code !== "SEMANTIC_MISMATCH") throw error
      mismatch = error.message
    }
    const pass = mismatch === undefined
    let artifact = ""
    if (pass === negated && received instanceof Session && received.shouldWriteFailureArtifacts()) {
      const files = await received.writeArtifacts("semantic-state")
      artifact = `\nArtifacts: ${files.directory}`
    }
    return {
      pass,
      message: () => (mismatch ?? `expected control ${JSON.stringify(control)} not to be ${state}`) + artifact,
    }
  },
}

export function extendTermaMatchers(expect: MatcherRegistry): void {
  expect.extend(termaMatchers)
}

declare module "vitest" {
  // Omit defaulted type parameters: Vitest 3 uses <T>, while Vitest 5 uses <R, T>.
  interface Assertion {
    toHaveScreenText(expected: string): Promise<void>
    toHaveSemanticState(...args: StateArgs): Promise<void>
  }

  interface AsymmetricMatchersContaining {
    toHaveScreenText(expected: string): Promise<void>
    toHaveSemanticState(...args: StateArgs): Promise<void>
  }
}
