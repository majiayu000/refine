export type OnboardingTaskKey = 'extracted' | 'searched' | 'reused'

export interface OnboardingTaskState {
  extracted: boolean
  searched: boolean
  reused: boolean
  updatedAt: number
}

const ONBOARDING_KEY = 'onboardingTasks'
const TASKS: OnboardingTaskKey[] = ['extracted', 'searched', 'reused']
const taskKey = (task: OnboardingTaskKey) => `${ONBOARDING_KEY}.${task}`

export function hasOnboardingChange(changes: Record<string, unknown>): boolean {
  return ONBOARDING_KEY in changes || TASKS.some((task) => taskKey(task) in changes)
}

const DEFAULT_ONBOARDING_STATE: OnboardingTaskState = {
  extracted: false,
  searched: false,
  reused: false,
  updatedAt: 0,
}

function normalizeOnboardingState(raw: unknown): OnboardingTaskState {
  if (!raw || typeof raw !== 'object') return { ...DEFAULT_ONBOARDING_STATE }
  const candidate = raw as Partial<OnboardingTaskState>
  return {
    extracted: candidate.extracted === true,
    searched: candidate.searched === true,
    reused: candidate.reused === true,
    updatedAt: typeof candidate.updatedAt === 'number' ? candidate.updatedAt : 0,
  }
}

export async function readOnboardingTaskState(): Promise<OnboardingTaskState> {
  try {
    const stored = await chrome.storage.local.get([ONBOARDING_KEY, ...TASKS.map(taskKey)])
    const state = normalizeOnboardingState(stored[ONBOARDING_KEY])
    for (const task of TASKS) {
      const timestamp = stored[taskKey(task)]
      if (typeof timestamp === 'number' && Number.isFinite(timestamp)) {
        state[task] = true
        state.updatedAt = Math.max(state.updatedAt, timestamp)
      }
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
    // Independent keys keep simultaneous completions in different tabs from overwriting each other.
    await chrome.storage.local.set({ [taskKey(task)]: Date.now() })
  } catch {
    // ignore storage failures
  }
}
