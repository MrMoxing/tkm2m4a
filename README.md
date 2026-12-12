# tkm2m4a

把全民K歌下载缓存的 `.tkm` 文件还原成标准 M4A/AAC 音频的小工具。

`.tkm` 并不是一种独立的音频编码，而是普通 MP4/M4A 容器被按文件偏移做了流异或后的结果。本工具按原 App 的算法逐字节还原，输出可直接播放的 `.m4a`，并从文件内嵌标签中恢复歌名和歌手。

## 特性

- 纯 Python 标准库实现，无第三方依赖
- 解密后输出标准 M4A（AAC 音轨），不重新编码、无音质损失
- 自动读取 M4A 的 `©nam` / `©ART` 标签，把随机 ID 文件名还原成「歌手 - 歌名」
- 支持批量转换、容器校验、信息查看、自检
- 加密模式可将 M4A 重新封装回 `.tkm`，用于测试

## 环境

Python 3.10 或更高版本，Windows / macOS / Linux 均可。

```bash
python tkm2m4a.py --selftest
```

## 快速开始

```bash
# 转换单个文件，输出同名 .m4a
python tkm2m4a.py 0007AXwf1AG1hO.tkm

# 批量转换，并自动按内嵌标签改名 + 校验容器结构
python tkm2m4a.py *.tkm --rename --check

# 只看时长和歌名，不生成文件
python tkm2m4a.py --info 0007AXwf1AG1hO.tkm

# 已转换但仍是随机名的文件，只改名
python tkm2m4a.py *.m4a --rename-only

# 自定义命名格式
python tkm2m4a.py *.tkm --rename --name-template "{title} - {artist}"
```

## 参数

| 参数 | 说明 |
| --- | --- |
| `inputs` | 一个或多个 `.tkm` / `.m4a` 文件 |
| `-o, --output` | 指定输出路径，仅单输入有效 |
| `-e, --encrypt` | 反向操作：把 M4A 封装成 `.tkm` |
| `-f, --force` | 覆盖已存在的输出文件 |
| `-q, --quiet` | 减少输出 |
| `--check` | 转换后校验 ISO-BMFF 结构（`ftyp` / `moov`） |
| `--info` | 只打印时长、歌手、歌名，不写文件 |
| `--rename` | 转换后按内嵌标签重命名 |
| `--rename-only` | 不转换，只重命名已有 M4A |
| `--name-template` | 命名模板，可用 `{title}` / `{artist}` / `{album}`，默认 `{artist} - {title}` |
| `--selftest` | 运行内置加解密往返自检 |

重命名时会自动清洗 Windows 非法字符；同名文件已存在时自动追加 ` (2)`、` (3)`，不会误覆盖。

## 原理

分析对象为全民K歌 10.5.38.278（arm64-v8a）。

调用链：

```text
b20/e.decodeTkm
  -> gj3/k3$a.a()
  -> M4aDecoder.init(String)
  -> libm4adec.so: native_init(path, false, false, null)
  -> M4aDecoder_F::init (0xCDA4 / 0xD060)
  -> read_callback (0xC8B0)
```

`M4aDecoder_F::init` 发现文件名以 `.tkm` 结尾时，会给 mp4ff 的读回调挂上解密逻辑。`read_callback` 在每次 `fread` 后，按 `ftell` 得到的**绝对文件偏移**逐字节异或：

```text
p   = pos < 0x8000 ? pos : pos % 0x7FFF
key = byte_51090[(p * p + 80923) & 0xFF]
plain[pos] = cipher[pos] ^ key
```

`byte_51090` 是 `libm4adec.so` 虚拟地址 `0x51090` 处的 256 字节表，已内置在脚本中。异或是自反运算，所以加密和解密共用同一套代码。

解密后的字节流就是完整的 MP4/M4A，`mdat` 中封装 AAC 音频，因此无需重新编码。

### 关于文件名

下载的 `.tkm` 使用随机 ID 命名，真实歌名和歌手写在 M4A 的 iTunes 元数据中：

- `moov/udta/meta/ilst` 下的 `©nam`（标题）
- `©ART`（歌手）
- `©alb`（专辑，这批缓存中通常为空）

### 关于原唱与伴奏

App 的 `obbligato/` 目录里**原唱和伴奏混放**，仅凭文件名无法区分。同目录下的 `info/*.info` 文件给出配对关系：

```json
{
  "ObbligatoId": "002TqE1R1sPerq",
  "SongFileId": "000MmA7S0v7ivt",
  "SongFileAddress": ".../obbligato/000MmA7S0v7ivt.tkm",
  "FileId": "000jFkNA0nOs9c",
  "FileAddress": ".../obbligato/000jFkNA0nOs9c.tkm"
}
```

其中 `SongFileId` 对应原唱，`FileId` 对应伴奏。同目录下的 `.udt` 文件为 0 字节下载标记，可忽略。

## 安卓端（Rust + shell）

`android/` 目录提供可直接在手机上运行的版本：

- `core/`：Rust 核心库，编译出 `libtkm2m4a.so`（导出 C ABI）
- `cli/`：动态链接该 `.so` 的命令行入口 `tkmcli`（Android shell 无法直接调用 `.so` 函数，故加这一层）
- `bin/arm64-v8a/`、`bin/armeabi-v7a/`：已编译好的 `.so` 与 `tkmcli`
- `build.sh`：在 PC 上用 NDK 交叉编译两个 ABI
- `readAll.sh`、`export.sh`：配套的手机端脚本

把整个 `android/` 目录 push 到手机（例如 `/data/local/tmp/tkm2m4a/`）。**可以在任意工作目录执行，不传参数会自动定位全民K歌的 `obbligato/` 目录**（MT 管理器里直接运行即可）：

```sh
# 1. 扫描全部歌曲，按内嵌标签生成 tkmList.txt（一行一首）
sh /data/local/tmp/tkm2m4a/readAll.sh

# 2. 编辑 tkmList.txt，删掉不想导出的行；以 # 开头的分类行会被忽略
# 3. 按列表导出 .m4a 到工具目录的 exported/
sh /data/local/tmp/tkm2m4a/export.sh
```

生成的列表按类别分区，同一首歌若同时有原唱和伴奏会自动加后缀，保证每行唯一：

```text
#伴奏
A-Lin - 天若有情 (伴奏)
许嵩 - 天龙八部之宿敌
#原唱
A-Lin - 天若有情 (原唱)
孙燕姿 - 我不难过
```

两个脚本也接受显式目录参数（传空字符串等价于自动定位），`export.sh` 还可以指定输出目录：

```sh
sh /data/local/tmp/tkm2m4a/readAll.sh /sdcard/Android/data/com.tencent.karaoke/files/obbligato
sh /data/local/tmp/tkm2m4a/export.sh  /sdcard/Android/data/com.tencent.karaoke/files/obbligato /sdcard/exported
```

`tkmList.txt` 默认写在**工具目录**（脚本所在处，如 `/data/local/tmp/tkm2m4a/`），方便直接用 MT 管理器编辑；若该路径已存在但不可写（例如残留的 root 属主文件），脚本会尝试删除重建，再不行就自动回退到 `/data/local/tmp/tkmList.txt` 或 `/sdcard/tkmList.txt` 并打印实际路径。可用环境变量 `TKM_HOME`（工具根目录，含 `bin/`）和 `TKM_LIST`（显式指定列表路径）覆盖默认行为。

`readAll.sh` 会在目标目录及其**上级目录**的 `info/` 中查找 `.info` 配对信息，据此区分原唱与伴奏（`obbligato/` 的 `info/` 实际在同级 `files/info/`，所以上级也要查）。`export.sh` 导出列表中保留的所有行，两类都可以选。输出目录默认为**工具根目录的 `exported/`**（如 `/data/local/tmp/tkm2m4a/exported/`），可用第二个参数指定其他目录；指定目录不可写时会自动回退到工具根目录。

如需重新编译（PC 上，需 Android NDK 27 与 Rust Android target）：

```bash
cd android && bash build.sh
```

## 已知限制

- 只支持默认 `.tkm` 路径。App 中另有一条带外部密钥的 RC4 分支（`Rc4Decrypt`），不适用于普通下载缓存。
- 部分歌曲本身只有短版/片段（例如样本中的「田馥甄 - 小幸运」约 92 秒），这不是转换造成的截断。可用 `--info` 先确认时长。
- 元数据为空的文件会回退到「未知歌手 - 未知标题」或保留原文件名。

## 免责声明

仅用于处理你自己合法下载/拥有的缓存文件。请不要用它传播受版权保护的音频内容。
