#!/system/bin/sh
# 按 tkmList.txt 中保留的歌名导出 .m4a 到 exported/ 目录
# 用法: ./export.sh [目录] [输出目录]     不传目录则自动定位应用目录
# 输出目录默认为工具根目录下的 exported/（可用第二个参数覆盖）
# 以 # 开头的分类行（#伴奏/#原唱）会被忽略，两类歌曲都可导出
# 可通过 TKM_HOME 指定工具根目录
# tkmList.txt 默认读取工具目录（脚本所在处），可用 TKM_LIST 覆盖

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
TOOL_HOME="${TKM_HOME:-$SCRIPT_DIR}"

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
    echo "未找到全民K歌伴奏目录，请手动指定：sh $0 <目录> [输出目录]" >&2
    exit 1
  }
fi
LIST="${TKM_LIST:-$TOOL_HOME/tkmList.txt}"
OUT="${2:-$TOOL_HOME/exported}"

[ -f "$LIST" ] || { echo "找不到列表文件: $LIST" >&2; exit 1; }
[ -r "$LIST" ] || { echo "列表文件不可读: $LIST" >&2; exit 1; }

# 显式指定的输出目录不可写时回退到工具根目录的 exported/
if [ "$OUT" != "$TOOL_HOME/exported" ] && { ! mkdir -p "$OUT" 2>/dev/null || [ ! -w "$OUT" ]; }; then
  echo "注意：$OUT 不可写，改用 $TOOL_HOME/exported"
  OUT="$TOOL_HOME/exported"
fi
mkdir -p "$OUT" || exit 1

echo "扫描目录: $DIR"
echo "列表文件: $LIST"
echo "输出目录: $OUT"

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

"$BIN" export "$DIR" "$LIST" "$OUT"
