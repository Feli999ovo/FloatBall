#!/usr/bin/env bash
# 仓库根目录运行 bash tools/check-updater-feed.sh。模拟 gh 的 --jq 输出，不访问网络或文件系统中的 feed。
set -eu
step=$(awk '/^        run: \|$/ {run=1; next} run {if (!sub(/^          /, "")) exit; print}' .github/workflows/updater-feed.yml)
step=${step//feed\/latest.json/\/dev\/null}

mkdir() { [[ "$*" == '-p feed' ]]; }
jq() {
  printf 'validate\n' >&2
  [[ "$scenario" != invalid ]]
}
gh() {
  case "$*" in
    'release view v1.2.3 --repo test/repo --json databaseId --jq .databaseId')
      printf 'release\n' >&2
      [[ "$scenario" == release_error ]] && return 1
      printf '42\n' ;;
    'api --paginate repos/test/repo/releases/42/assets?per_page=100 --jq '*'.name == "latest.json"'*)
      printf 'assets\n' >&2
      [[ "$scenario" == missing ]] && return 0
      printf '73\n'
      # 即使前一页已有匹配，后续页查询出错也必须失败。
      [[ "$scenario" != query_error ]] ;;
    'api repos/test/repo/releases/assets/73 -H Accept: application/octet-stream')
      printf 'download\n' >&2
      [[ "$scenario" != download_error ]] ;;
    'api --paginate repos/test/repo/releases?per_page=100 --jq '*'.tag_name == "updater"'*)
      printf 'target\n' >&2
      [[ "$scenario" == target_error ]] && return 1
      [[ "$scenario" == first ]] && return 0
      printf '84\n' ;;
    'release create updater '*) printf 'create\n' >&2 ;;
    'release upload updater /dev/null --repo test/repo --clobber') printf 'upload\n' >&2 ;;
    *) printf 'unexpected gh: %s\n' "$*" >&2; return 99 ;;
  esac
}

check() {
  local trace status=0
  trace=$(scenario="$1" TAG=v1.2.3 GITHUB_REPOSITORY=test/repo bash -e -c "$(declare -f gh jq mkdir)
$step" 2>&1 >/dev/null) || status=$?
  if [[ $status != "$2" || ${trace//$'\n'/ } != "$3" ]]; then
    printf 'FAIL %s: exit=%s\n%s\n' "$1" "$status" "$trace" >&2
    exit 1
  fi
  printf 'PASS %s\n' "$1"
}

check release_error  1 'release'
check missing        0 'release assets'
check query_error    1 'release assets'
check download_error 1 'release assets download'
check invalid        1 'release assets download validate'
check target_error   1 'release assets download validate target'
check success        0 'release assets download validate target upload'
check first          0 'release assets download validate target create upload'
