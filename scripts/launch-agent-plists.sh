# LaunchAgent plist writers for install-local.sh, which defines write_file
# and xml_escape and sources this file.

write_server_plist() {
  local path="$1"
  local cargo_bin="$2"
  local path_env="$3"
  local home_xml server_bin_xml wrapper_xml path_xml token_xml="" cors_xml=""
  local server_bin="${cargo_bin}/refine-server"
  local wrapper="${installed_scripts}/run-refine-server.sh"
  home_xml="$(printf '%s' "$HOME" | xml_escape)"
  path_xml="$(printf '%s' "$path_env" | xml_escape)"

  if [[ "$auth_mode" == "token" ]]; then
    local token_file="${HOME}/.refine/refine-server.token"
    write_server_token_file "$token_file"
    token_xml="<key>REFINE_API_TOKEN_FILE</key>
    <string>$(printf '%s' "$token_file" | xml_escape)</string>"
  else
    rm -f "${HOME}/.refine/refine-server.token" "${HOME}/.refine/run-refine-server.sh"
    token_xml="<key>REFINE_DEV_ANON</key>
    <string>1</string>"
  fi
  cors_xml="$(refine_server_trusted_origins_xml "$ui_dev_enabled")"
  server_bin_xml="$(printf '%s' "$server_bin" | xml_escape)"
  wrapper_xml="$(printf '%s' "$wrapper" | xml_escape)"

  write_file "$path" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>com.lifcc.refine-server</string>
  <key>ProgramArguments</key>
  <array>
    <string>/bin/bash</string>
    <string>${wrapper_xml}</string>
    <string>${server_bin_xml}</string>
  </array>
  <key>WorkingDirectory</key>
  <string>${home_xml}</string>
  <key>EnvironmentVariables</key>
  <dict>
    <key>PATH</key>
    <string>${path_xml}</string>
    ${token_xml}
${cors_xml}
  </dict>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <true/>
  <!-- Avoid a tight loop if the server repeatedly fails at startup. -->
  <key>ThrottleInterval</key>
  <integer>30</integer>
  <key>StandardOutPath</key>
  <string>${home_xml}/Library/Logs/refine-server.log</string>
  <key>StandardErrorPath</key>
  <string>${home_xml}/Library/Logs/refine-server.err.log</string>
</dict>
</plist>
EOF
}

write_calendar_plist() {
  local path="$1"
  local label="$2"
  local script_path="$3"
  local log_path="$4"
  local hour="$5"
  local minute="$6"
  local weekday="${7:-}"
  local home_xml script_xml log_xml weekday_block=""
  home_xml="$(printf '%s' "$HOME" | xml_escape)"
  script_xml="$(printf '%s' "$script_path" | xml_escape)"
  log_xml="$(printf '%s' "$log_path" | xml_escape)"
  if [[ -n "$weekday" ]]; then
    weekday_block="    <key>Weekday</key>
    <integer>${weekday}</integer>"
  fi

  write_file "$path" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>${label}</string>
  <key>ProgramArguments</key>
  <array>
    <string>/bin/bash</string>
    <string>${script_xml}</string>
  </array>
  <key>WorkingDirectory</key>
  <string>${home_xml}</string>
  <key>StartCalendarInterval</key>
  <dict>
    <key>Hour</key>
    <integer>${hour}</integer>
    <key>Minute</key>
    <integer>${minute}</integer>
${weekday_block}
  </dict>
  <key>StandardOutPath</key>
  <string>${log_xml}</string>
  <key>StandardErrorPath</key>
  <string>${log_xml}</string>
</dict>
</plist>
EOF
}

# Login and hourly: rerun a daily or weekly job whose calendar slot was missed
# (machine off) or failed. See scripts/catch-up.sh.
write_catch_up_plist() {
  local path="$1"
  local script_path="$2"
  local log_path="$3"
  local home_xml script_xml log_xml
  home_xml="$(printf '%s' "$HOME" | xml_escape)"
  script_xml="$(printf '%s' "$script_path" | xml_escape)"
  log_xml="$(printf '%s' "$log_path" | xml_escape)"

  write_file "$path" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>com.lifcc.refine-catch-up</string>
  <key>ProgramArguments</key>
  <array>
    <string>/bin/bash</string>
    <string>${script_xml}</string>
  </array>
  <key>WorkingDirectory</key>
  <string>${home_xml}</string>
  <key>RunAtLoad</key>
  <true/>
  <key>StartInterval</key>
  <integer>3600</integer>
  <key>StandardOutPath</key>
  <string>${log_xml}</string>
  <key>StandardErrorPath</key>
  <string>${log_xml}</string>
</dict>
</plist>
EOF
}

write_ui_plist() {
  local path="$1"
  local bun_bin="$2"
  local path_env="$3"
  local ui_dir="${repo_root}/apps/desktop/ui"
  local bun_xml home_xml path_xml ui_xml
  bun_xml="$(printf '%s' "$bun_bin" | xml_escape)"
  home_xml="$(printf '%s' "$HOME" | xml_escape)"
  path_xml="$(printf '%s' "$path_env" | xml_escape)"
  ui_xml="$(printf '%s' "$ui_dir" | xml_escape)"

  write_file "$path" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>com.lifcc.refine-ui-dev</string>
  <key>ProgramArguments</key>
  <array>
    <string>${bun_xml}</string>
    <string>run</string>
    <string>--cwd</string>
    <string>${ui_xml}</string>
    <string>dev</string>
  </array>
  <key>WorkingDirectory</key>
  <string>${home_xml}</string>
  <key>EnvironmentVariables</key>
  <dict>
    <key>HOME</key>
    <string>${home_xml}</string>
    <key>PATH</key>
    <string>${path_xml}</string>
  </dict>
  <key>RunAtLoad</key>
  <true/>
  <!-- A development UI is started once per login. If it exits, launchd keeps
       the failure visible instead of entering an unbounded crash loop. -->
  <key>ThrottleInterval</key>
  <integer>30</integer>
  <key>StandardOutPath</key>
  <string>${home_xml}/Library/Logs/refine-ui-dev.out.log</string>
  <key>StandardErrorPath</key>
  <string>${home_xml}/Library/Logs/refine-ui-dev.err.log</string>
</dict>
</plist>
EOF
}

write_portrait_plist() {
  local path="$1"
  local agent_bin="$2"
  local path_env="$3"
  local script_path="${installed_scripts}/cognitive-portrait.sh"
  local runtime_root="${refine_dir}"
  local repo_xml portrait_dir_xml script_xml agent_xml path_xml refine_bin_xml home_xml
  home_xml="$(printf '%s' "$HOME" | xml_escape)"
  repo_xml="$(printf '%s' "$runtime_root" | xml_escape)"
  portrait_dir_xml="$(printf '%s' "$cognitive_portrait_dir" | xml_escape)"
  script_xml="$(printf '%s' "$script_path" | xml_escape)"
  agent_xml="$(printf '%s' "$agent_bin" | xml_escape)"
  path_xml="$(printf '%s' "$path_env" | xml_escape)"
  refine_bin_xml="$(printf '%s' "$portrait_refine_bin" | xml_escape)"

  write_file "$path" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>com.lifcc.refine-cognitive-portrait</string>
  <key>ProgramArguments</key>
  <array>
    <string>/bin/bash</string>
    <string>${script_xml}</string>
  </array>
  <key>WorkingDirectory</key>
  <string>${repo_xml}</string>
  <key>EnvironmentVariables</key>
  <dict>
    <key>HOME</key>
    <string>${home_xml}</string>
    <key>PATH</key>
    <string>${path_xml}</string>
    <key>REFINE_PORTRAIT_AGENT</key>
    <string>${agent_xml}</string>
    <key>REFINE_ROOT</key>
    <string>${repo_xml}</string>
    <key>REFINE_PORTRAIT_DIR</key>
    <string>${portrait_dir_xml}</string>
    <key>REFINE_COGNITIVE_PORTRAIT_REFINE_BIN</key>
    <string>${refine_bin_xml}</string>
    <key>REFINE_PORTRAIT_LOCK_WAIT_SECONDS</key>
    <string>14400</string>
  </dict>
  <key>StartCalendarInterval</key>
  <dict>
    <key>Weekday</key>
    <integer>0</integer>
    <key>Hour</key>
    <integer>10</integer>
    <key>Minute</key>
    <integer>0</integer>
  </dict>
  <key>StandardOutPath</key>
  <string>${home_xml}/Library/Logs/refine-portrait.log</string>
  <key>StandardErrorPath</key>
  <string>${home_xml}/Library/Logs/refine-portrait.log</string>
</dict>
</plist>
EOF
}
