# Runtime scripts that install-local.sh copies to ~/.refine/scripts.
# doctor-local.sh and test-install-local.sh check the same list.
# shellcheck disable=SC2034
REFINE_RUNTIME_SCRIPTS=(
  catch-up.sh
  collect-cognitive-portrait.sh
  cognitive-portrait.sh
  daily-refresh.sh
  load-llm-env.sh
  quota-time.sh
  run-refine-server.sh
  runtime-job-lock.sh
  validate-cognitive-portrait.sh
  weekly-insights.sh
)
