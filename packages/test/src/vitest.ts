import {
  IncompleteCaptureError, Screen, Semantic, SemanticLocator, Session, TermaError,
  type SemanticOptions, type SemanticReadOptions, type SemanticState, type SemanticTarget,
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
type StateArgs = LocatorState | [target: SemanticTarget, state: SemanticState, options?: SemanticOptions]
type LocatorCount = [count: number, options?: SemanticReadOptions]
type CountArgs = LocatorCount | [target: SemanticTarget, count: number, options?: SemanticReadOptions]

function isLocatorState(args: StateArgs): args is LocatorState {
  return typeof args[1] !== "string"
}

async function semanticMatcherResult(
  context: unknown, session: Session | undefined, assertion: () => Promise<unknown>,
  failureMessage: string, artifactName: string,
): Promise<MatcherResult> {
  const negated = (context as { isNot?: boolean } | undefined)?.isNot === true
  let mismatch: string | undefined
  try {
    await assertion()
  } catch (error) {
    // Invalid observations must also fail under `.not`.
    if (!(error instanceof TermaError) || error.code !== "SEMANTIC_MISMATCH") throw error
    mismatch = error.message
  }
  const pass = mismatch === undefined
  let artifact = ""
  if (pass === negated && session?.shouldWriteFailureArtifacts()) {
    const files = await session.writeArtifacts(artifactName)
    artifact = `\nArtifacts: ${files.directory}`
  }
  return {
    pass,
    message: () => (mismatch ?? failureMessage) + artifact,
  }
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
    let session: Session | undefined
    let assertion: () => Promise<unknown>
    let description: string
    let state: SemanticState
    if (isLocatorState(args)) {
      if (!(received instanceof SemanticLocator)) {
        throw new TypeError("toHaveSemanticState(state, options?) expects a Terma SemanticLocator")
      }
      const locator = received
      const [expected, options] = args
      state = expected
      session = locator.session
      description = typeof locator.control === "string"
        ? `control ${JSON.stringify(locator.control)}` : "semantic selector"
      assertion = () => locator.assert(expected, options)
    } else {
      if (!(received instanceof Session) && !(received instanceof Semantic)) {
        throw new TypeError("toHaveSemanticState(target, state, options?) expects a Terma Session or Semantic")
      }
      const [target, expected, options] = args
      state = expected
      session = received instanceof Session ? received : undefined
      const semantic = received instanceof Session ? received.semantic : received
      description = typeof target === "string" ? `control ${JSON.stringify(target)}` : "semantic selector"
      assertion = () => semantic.assert(target, expected, options)
    }
    return semanticMatcherResult(
      this, session, assertion, `expected ${description} not to be ${state}`, "semantic-state",
    )
  },

  async toHaveCount(
    this: unknown, received: unknown, ...args: CountArgs
  ): Promise<MatcherResult> {
    let session: Session | undefined
    let assertion: () => Promise<unknown>
    let description: string
    let count: number
    if (received instanceof SemanticLocator) {
      const [expected, options] = args as LocatorCount
      count = expected
      session = received.session
      description = typeof received.control === "string"
        ? `control ${JSON.stringify(received.control)}` : "semantic selector"
      assertion = () => received.assertCount(expected, options)
    } else {
      if (!(received instanceof Session) && !(received instanceof Semantic)) {
        throw new TypeError("toHaveCount expects a Terma SemanticLocator, Session, or Semantic")
      }
      const [target, expected, options] = args as [SemanticTarget, number, SemanticReadOptions?]
      count = expected
      session = received instanceof Session ? received : undefined
      const semantic = received instanceof Session ? received.semantic : received
      description = typeof target === "string" ? `control ${JSON.stringify(target)}` : "semantic selector"
      assertion = () => semantic.assertCount(target, expected, options)
    }
    return semanticMatcherResult(
      this, session, assertion, `expected ${description} not to have count ${count}`, "semantic-count",
    )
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
    toHaveCount(...args: CountArgs): Promise<void>
  }

  interface AsymmetricMatchersContaining {
    toHaveScreenText(expected: string): Promise<void>
    toHaveSemanticState(...args: StateArgs): Promise<void>
    toHaveCount(...args: CountArgs): Promise<void>
  }
}
