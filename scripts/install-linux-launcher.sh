#!/usr/bin/env bash
set -euo pipefail

app_id=com.frpcpilot.app
app_dir="$(cd -- "$(dirname -- "$0")" && pwd -P)"
executable="$app_dir/frpcpilot"
if [[ ! -x "$executable" || ! -f "$app_dir/icon.png" ]]; then
  echo 'Run this script from the extracted FrpcPilot package.' >&2
  exit 1
fi

data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
if [[ "$data_home" != /* ]]; then
  data_home="$HOME/.local/share"
fi
launcher_dir="$data_home/applications"
icon_dir="$data_home/icons/hicolor/512x512/apps"
install -d "$launcher_dir" "$icon_dir"
install -m 644 "$app_dir/icon.png" "$icon_dir/$app_id.png"

# Escape the quoted Exec argument, then escape backslashes again for the desktop entry value.
exec_path="${executable//\\/\\\\}"
exec_path="${exec_path//\"/\\\"}"
exec_path="${exec_path//\$/\\\$}"
exec_path="${exec_path//\`/\\\`}"
exec_path="${exec_path//%/%%}"
exec_path="${exec_path//\\/\\\\}"
exec_path="${exec_path//$'\n'/\\n}"
exec_path="${exec_path//$'\r'/\\r}"
exec_path="${exec_path//$'\t'/\\t}"

cat > "$launcher_dir/$app_id.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=FrpcPilot
Exec="$exec_path"
Icon=$app_id
Terminal=false
Categories=Network;
StartupWMClass=$app_id
EOF
