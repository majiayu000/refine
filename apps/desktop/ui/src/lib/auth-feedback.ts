// Each action owns its status line until another apply/clear starts.
export function createAuthFeedback(write: (message: string) => void) {
  let latest = 0
  return () => {
    const operation = ++latest
    return (message: string) => {
      if (operation === latest) write(message)
    }
  }
}
