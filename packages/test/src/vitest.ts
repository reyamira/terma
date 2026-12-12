import {
  IncompleteCaptureError, Screen, Semantic, SemanticLocator, Session, TermaError,
  type SemanticCountMatch, type SemanticMatch, type SemanticOptions, type SemanticReadOptions,
  type SemanticState, type SemanticTarget,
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

async function semanticMatcherResult<T extends SemanticMatch<SemanticState, SemanticTarget> | SemanticCountMatch>(
  context: unknown, session: Session | undefined, assertion: () => Promise<T>,
  failureMessage: (receipt: T) => string, expected: SemanticState | number,
): Promise<MatcherResult> {
  const negated = (context as { isNot?: boolean } | undefined)?.isNot === true
  let result: T | TermaError
  try {
    result = await assertion()
  } catch (error) {
    // Invalid observations must also fail under `.not`.
    if (!(error instanceof TermaError) || error.code !== "SEMANTIC_MISMATCH") throw error
    result = error
  }
  const pass = !(result instanceof TermaError)
  const directory = pass === negated ? await session?.writeSemanticFailure(expected, result) : undefined
  const artifact = directory ? `\nArtifacts: ${directory}` : ""
  return {
    pass,
    message: () => (result instanceof TermaError ? result.message : failureMessage(result)) + artifact,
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
    let assertion: () => Promise<SemanticMatch<SemanticState, SemanticTarget>>
    let state: SemanticState
    if (isLocatorState(args)) {
      if (!(received instanceof SemanticLocator)) {
        throw new TypeError("toHaveSemanticState(state, options?) expects a Terma SemanticLocator")
      }
      const locator = received
      const [expected, options] = args
      state = expected
      session = locator.session
      assertion = () => locator.assert(expected, options)
    } else {
      if (!(received instanceof Session) && !(received instanceof Semantic)) {
        throw new TypeError("toHaveSemanticState(target, state, options?) expects a Terma Session or Semantic")
      }
      const [target, expected, options] = args
      state = expected
      session = received instanceof Session ? received : undefined
      const semantic = received instanceof Session ? received.semantic : received
      assertion = () => semantic.assert(target, expected, options)
    }
    return semanticMatcherResult(
      this, session, assertion,
      (receipt) => `expected semantic target not to be ${state}; observed ${receipt.state} on pane ${receipt.pane}`
        + (receipt.element === undefined ? "" : `, element ${receipt.element}`),
      state,
    )
  },

  async toHaveCount(
    this: unknown, received: unknown, ...args: CountArgs
  ): Promise<MatcherResult> {
    let session: Session | undefined
    let assertion: () => Promise<SemanticCountMatch>
    let count: number
    if (received instanceof SemanticLocator) {
      const [expected, options] = args as LocatorCount
      count = expected
      session = received.session
      assertion = () => received.assertCount(expected, options)
    } else {
      if (!(received instanceof Session) && !(received instanceof Semantic)) {
        throw new TypeError("toHaveCount expects a Terma SemanticLocator, Session, or Semantic")
      }
      const [target, expected, options] = args as [SemanticTarget, number, SemanticReadOptions?]
      count = expected
      session = received instanceof Session ? received : undefined
      const semantic = received instanceof Session ? received.semantic : received
      assertion = () => semantic.assertCount(target, expected, options)
    }
    return semanticMatcherResult(
      this, session, assertion,
      (receipt) => `expected semantic target not to have count ${count}; observed count ${receipt.count} on pane ${receipt.pane}`,
      count,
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
