#!/system/bin/sh
# 扫描全民K歌伴奏目录，生成按 #伴奏 / #原唱 分类的 tkmList.txt
# 用法: ./readAll.sh [目录]        不传目录则自动定位应用目录
# 可通过 TKM_HOME 指定工具根目录（含 bin/）
# tkmList.txt 默认写在工具目录（脚本所在处，便于直接编辑），可用 TKM_LIST 覆盖

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
TOOL_HOME="${TKM_HOME:-$SCRIPT_DIR}"

# 自动定位 com.tencent.karaoke 的 obbligato 目录（与当前工作目录无关）
find_app_dir() {
  for d in \
    /sdcard/Android/data/com.tencent.karaoke/files/obbligato \
    /storage/emulated/0/Android/data/com.tencent.karaoke/files/obbligato \
    /sdcard/Android/data/com.tencent.karaoke/files \
    /storage/emulated/0/Android/data/com.tencent.karaoke/files; do
    [ -d "$d" ] || continue
    if [ -n "$(ls "$d"/*.tkm 2>/dev/null)" ]; then
      printf '%s\n' "$d"
      return 0
    fi
  done
  if command -v find >/dev/null 2>&1; then
    found="$(find /sdcard/Android/data -type d -name obbligato 2>/dev/null | head -n 1)"
    if [ -n "$found" ]; then
      printf '%s\n' "$found"
      return 0
    fi
  fi
  return 1
}

if [ $# -ge 1 ] && [ -n "$1" ]; then
  DIR="$1"
else
  DIR="$(find_app_dir)" || {
    echo "未找到全民K歌伴奏目录，请手动指定：sh $0 <目录>" >&2
    exit 1
  }
fi
LIST="${TKM_LIST:-$TOOL_HOME/tkmList.txt}"
echo "扫描目录: $DIR"

# 列表文件若已存在但不可写（例如残留的 root 属主文件），尝试删除；
# 仍不可写时依次回退到 /data/local/tmp 与 /sdcard 下的同名文件。
resolve_list() {
  wanted="$1"
  for target in "$wanted" "$TOOL_HOME/tkmList.txt" /data/local/tmp/tkmList.txt /sdcard/tkmList.txt; do
    [ -n "$target" ] || continue
    parent="$(dirname "$target")"
    if [ -e "$target" ]; then
      [ -w "$target" ] && { printf '%s\n' "$target"; return 0; }
      if [ -w "$parent" ] && rm -f "$target" 2>/dev/null; then
        printf '%s\n' "$target"
        return 0
      fi
    elif [ -d "$parent" ] && [ -w "$parent" ]; then
      printf '%s\n' "$target"
      return 0
    fi
  done
  return 1
}

LIST="$(resolve_list "$LIST")" || {
  echo "无法找到可写的 tkmList.txt 路径，请设置 TKM_LIST。" >&2
  exit 1
}
if [ "$LIST" != "${TKM_LIST:-$TOOL_HOME/tkmList.txt}" ]; then
  echo "注意：原路径不可写，已改用 $LIST"
fi

# /sdcard 通常 noexec，二进制无法直接运行；此时自动复制到 /data/local/tmp。
resolve_bin() {
  case "$(uname -m)" in
    aarch64) ABIS="arm64-v8a armeabi-v7a" ;;
    armv7l|armv8l) ABIS="armeabi-v7a arm64-v8a" ;;
    *) ABIS="arm64-v8a armeabi-v7a" ;;
  esac

  for base in "$TOOL_HOME" "$TOOL_HOME/android" "/data/local/tmp/tkm2m4a"; do
    for abi in $ABIS; do
      src="$base/bin/$abi/tkmcli"
      lib="$base/bin/$abi/libtkm2m4a.so"
      [ -f "$src" ] || continue

      if [ -x "$src" ] && [ -f "$lib" ]; then
        echo "$src"
        return 0
      fi

      runtime="/data/local/tmp/tkm2m4a_$abi"
      if mkdir -p "$runtime" 2>/dev/null \
         && cp "$src" "$lib" "$runtime/" 2>/dev/null \
         && chmod 755 "$runtime/tkmcli" "$runtime/libtkm2m4a.so" 2>/dev/null; then
        echo "$runtime/tkmcli"
        return 0
      fi
    done
  done
  return 1
}

BIN="$(resolve_bin)"
if [ -z "$BIN" ]; then
  echo "找不到可执行的 tkmcli。" >&2
  echo "脚本目录: $SCRIPT_DIR" >&2
  echo "请把 android/bin/ 与脚本放在一起，或设置 TKM_HOME=/data/local/tmp/tkm2m4a" >&2
  exit 1
fi

LIBDIR="$(dirname "$BIN")"
export LD_LIBRARY_PATH="$LIBDIR${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"

"$BIN" list "$DIR" "$LIST" || exit 1
echo "--- $LIST ---"
cat "$LIST"
