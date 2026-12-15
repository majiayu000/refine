export type OnboardingTaskKey = 'extracted' | 'searched' | 'reused'

export interface OnboardingTaskState {
  extracted: boolean
  searched: boolean
  reused: boolean
}

const ONBOARDING_KEY = 'onboardingTasks'

// Content scripts and the popup write independently. A success in one
// context must not replace a concurrent success from another context.
const TASKS: OnboardingTaskKey[] = ['extracted', 'searched', 'reused']
const taskKey = (task: OnboardingTaskKey) => `${ONBOARDING_KEY}.${task}`
const STORAGE_KEYS = [ONBOARDING_KEY, ...TASKS.map(taskKey)]

export function onboardingChanged(changes: Record<string, unknown>): boolean {
  return STORAGE_KEYS.some((key) => Object.prototype.hasOwnProperty.call(changes, key))
}

const DEFAULT_ONBOARDING_STATE: OnboardingTaskState = {
  extracted: false,
  searched: false,
  reused: false,
}

function normalizeOnboardingState(raw: unknown): OnboardingTaskState {
  if (!raw || typeof raw !== 'object') return { ...DEFAULT_ONBOARDING_STATE }
  const candidate = raw as Partial<OnboardingTaskState>
  return {
    extracted: candidate.extracted === true,
    searched: candidate.searched === true,
    reused: candidate.reused === true,
  }
}

export async function readOnboardingTaskState(): Promise<OnboardingTaskState> {
  try {
    const stored = await chrome.storage.local.get(STORAGE_KEYS)
    // Keep existing progress without rewriting the legacy aggregate.
    const state = normalizeOnboardingState(stored[ONBOARDING_KEY])
    for (const task of TASKS) {
      if (stored[taskKey(task)] === true) state[task] = true
    }
    return state
  } catch {
    return { ...DEFAULT_ONBOARDING_STATE }
  }
}

export async function markOnboardingTask(task: OnboardingTaskKey): Promise<void> {
  try {
    const current = await readOnboardingTaskState()
    if (current[task]) return
    await chrome.storage.local.set({ [taskKey(task)]: true })
  } catch {
    // ignore storage failures
  }
}
