# lxmusic-api-rust

为 lxserver 和 LX Music 提供播放链接、歌曲信息和歌词。

## 启动

运行 `uname -m` 查看服务器架构，选择对应的二进制文件。以下命令以 `lxmusic-api-rust-x86_64` 为例，ARM64 服务器请使用 `lxmusic-api-rust-aarch64`。

运行 `./lxmusic-api-rust-x86_64 -v` 或 `./lxmusic-api-rust-x86_64 --version` 可查看版本号，程序输出后直接退出。

API 仅以 Linux systemd 系统服务运行。将二进制文件放在固定目录，进入该目录执行以下命令。程序会自动注册服务、启动并启用开机自启。缺少 systemd 时会报错退出。

若已安装旧名称的服务，请先停用旧服务，再在原 `data.db` 所在目录启动新程序，避免端口冲突。

```sh
sudo ./lxmusic-api-rust-x86_64
sudo journalctl -u lxmusic-api-rust -o cat -g 'Initial admin key'
```

打开本机后台 <http://127.0.0.1:10000/admin>，使用日志中的 `admin_key` 登录。自动生成的管理密钥只在首次启动时输出，请妥善保存。同一 IP 连续输错 3 次会锁定 24 小时。

配置和账号保存在启动目录的 `data.db`。如需单独初始化数据库，可执行 `./lxmusic-api-rust-x86_64 --init`，完成后程序直接退出。

## 接入客户端

### 在线音源脚本

```
https://www.cinderhk.top/lx-rust-source-prod.js
```

复制上方脚本地址，在支持洛雪音源的客户端中选择「在线导入」，粘贴地址并确认即可。

### 接入自建服务

> **请保持 lxserver 与 lxmusic-api-rust 所在服务器的系统时间同步。** 两端时区可以不同。请求时间戳与服务端时间相差超过 60 秒时，签名校验会失败并返回 HTTP 403。建议两端都启用 NTP 自动校时。

1. 在 **系统设置 → API 签名 → 新增密钥** 中先复制密钥，再点击 **加入列表 → 保存设置**。签名密钥立即生效，保存后只显示末 6 位。
2. 复制 [lxserver 脚本](dist/lx-rust-source.js)（全部平台）或 [LX Music 移动端脚本](dist/lx-mobile-source.js)（除汽水外的五个平台）。
3. 将 `CONFIG.baseUrl` 设为服务根地址（不含 `/admin`），`CONFIG.signingKey` 设为刚复制的签名密钥，保存后导入客户端。请勿公开含密钥的脚本。

默认仅监听本机。远程使用时配置 HTTPS 反向代理，在 **系统设置** 中将 **公开地址** 填为客户端可访问的 HTTPS 地址，用于生成媒体链接。修改地址后点击 **保存设置 → 重启服务**。

## 音源账号

每个平台支持一个账号。扫码或 SIM 授权后点击 **保存并使用**，在 **续期计划** 查看检查和续期时间。

| 平台 | 接入方式 | 续期 |
| --- | --- | --- |
| QQ 音乐 `tx`、酷狗音乐 `kg`、网易云音乐 `wy` | 扫码登录 | 自动续期 |
| 汽水音乐 `qishui` | 扫码登录 | 失效后重新扫码 |
| 咪咕音乐 `mg` | 中国移动 SIM 登录（实机待验证） | 失效后重新登录 |
| 酷我音乐 `kw` | 点击 **配置** 修改数据库中的默认值，保存即生效 | 无需续期 |

## 接口

- `GET /health` 检查服务状态，无需签名。
- `GET /sources` 查询平台和音质，`GET /url` 获取播放链接，`GET /info` 获取歌曲信息，`GET /lyric` 获取歌词。均需 [LX1 签名](web/src/utils/signature.ts)，客户端脚本会自动生成。
- 取链示例为 `/url?source=kw&songId=94237&quality=128k`。返回的 `/media` 限时链接请原样使用，服务重启后失效。

## 构建与更新

构建需要 Rust 1.88+、C/C++ 工具链、CMake、Make、UPX、Node.js 和 npm。在项目根目录运行 `make`，生成已嵌入后台的 `bin/lxmusic-api-rust-<架构>`。已配置交叉编译工具链时，可用 `make TARGET=aarch64-unknown-linux-gnu` 生成 `bin/lxmusic-api-rust-aarch64`。

从无架构后缀的旧版升级时，在原 `data.db` 所在目录用 `sudo` 运行一次新文件，程序会更新 systemd 的启动路径。服务名仍为 `lxmusic-api-rust`。

修改前端或后端后，重新构建并替换部署目录中的二进制文件，保留 `data.db`，然后重启服务。

```sh
sudo systemctl restart lxmusic-api-rust
sudo journalctl -u lxmusic-api-rust -f -o cat
```

## 界面预览

<img width="3840" height="1934" alt="lxmusic-api-rust 界面截图" title="lxmusic-api-rust 界面预览" src="https://github.com/user-attachments/assets/2ea7821b-90c5-4841-a138-2d283f9b561a" />

## 免责声明

1. **版权与数据清理**　使用本项目或体验脚本时，可能会下载或缓存音乐、歌词、封面等受版权保护的内容。相关版权归各自的权利人所有，本项目不提供版权授权。请仅在授权范围内使用相关内容，并在数据生成后 **24 小时内** 清除相关下载文件和缓存。
2. **责任承担**　请自行评估使用本项目及体验脚本的风险。在适用法律允许的范围内，因使用或无法使用本项目及体验脚本而造成的直接、间接、特殊、偶然或其他相关损失，由使用者自行承担。
