use crate::error::ApiError;
use std::borrow::Cow;

// Keep the client-facing messages intact. Only the log summary uses English.
// The raw upstream response is logged separately and never passes through here.
pub fn error_reason(error: &ApiError) -> Cow<'static, str> {
    if error.private_detail {
        return Cow::Borrowed("Upstream request failed");
    }
    let message = error.message.as_str();
    let reason = match message {
        "仅支持热加载五个平台的账号和平台配置，其他更改需要重启" => {
            "Only account and source settings support hot reload. Restart for other changes"
        }
        "平台不参与账号管理" => "Account management is unavailable for this source",
        "续期任务等待重试" => "Renewal retry pending",
        "账号不可用，请检查平台登录状态" => {
            "Account unavailable, check the login status"
        }
        "账号已变化或不支持本地续期" => "Account changed or local renewal unavailable",
        "请求签名无效、已过期或已使用，请检查密钥和设备时间" => {
            "Invalid, expired or replayed request signature"
        }
        "配置已被其他页面修改，请重新加载" => "Settings conflict",
        "服务正在重启，请稍后重试" => "Service restart in progress",
        "无法监听新地址，请检查 IP 或端口占用" => "New listen address unavailable",
        "当前实例无法自行重启" => "Service restart unavailable",
        "设置值无效，请检查输入" => "Invalid settings",
        "接口不存在" => "Endpoint not found",
        "该平台已在配置中禁用" => "Source disabled in configuration",
        "请求过多，请稍后重试" => "Too many requests",
        "需要 quality 查询参数" => "Missing quality parameter",
        "需要 source 和 songId 查询参数" => "Missing source or songId parameter",
        "汽水加密音频容器或密钥格式不受支持" => {
            "Unsupported Qishui audio container or key format"
        }
        "本地处理超时：等待上游结果超时" => {
            "Timed out waiting for upstream response"
        }
        "Secret key 无效" => "Invalid secret key",
        "Secret 输入或随机值无效" => "Invalid secret input or nonce",
        "无法生成 Secret 随机值" => "Failed to generate nonce",
        "酷我音频 ekey 无效或格式不受支持" => "Invalid or unsupported Kuwo audio key",
        "咪咕未受理登录，请确认本人号码支持中国移动 SIM 登录，稍后再试" => {
            "Migu rejected SIM login, check mobile number eligibility"
        }
        "咪咕未确认登录，可能已取消或超时。原账号已保留" => {
            "Migu login canceled or timed out, keeping current account"
        }
        "咪咕未返回有效登录结果，原账号已保留" => {
            "Invalid Migu login result, keeping current account"
        }
        "咪咕登录请求过于频繁，请稍后再试" => "Migu login rate limit exceeded",
        "手机已确认，咪咕音乐未能验证登录，原账号已保留" => {
            "Phone confirmed but Migu Music verification failed, keeping current account"
        }
        "无法连接咪咕登录服务，请稍后再试" => {
            "Could not connect to Migu login service"
        }
        "汽水暂不接受当前登录接口版本（4031），请更新服务。原登录已保留" => {
            "Qishui rejected the login API version (4031), update the service"
        }
        "汽水未接受本次登录，请稍后重试" => "Qishui rejected the login request",
        "汽水未确认当前扫码状态，请重新扫码" => {
            "Qishui scan status unavailable, scan again"
        }
        "汽水未返回可用的登录信息，请重新扫码" => {
            "Unusable Qishui login data, scan again"
        }
        "汽水未返回扫码票据" => "Missing Qishui QR ticket",
        "汽水未返回登录信息，请重新扫码" => "Missing Qishui login data, scan again",
        "汽水登录响应格式异常" => "Invalid Qishui login response",
        "汽水登录回调地址无效" => "Invalid Qishui callback URL",
        "汽水要求额外身份验证。请在官方客户端完成验证后重新扫码，本次登录未保存" => {
            "Qishui requires additional verification in the official app"
        }
        "汽水请求过于频繁，请稍后重试" => "Qishui rate limit exceeded",
        "汽水返回的二维码地址与本次登录不匹配" => {
            "Qishui QR URL does not match the current login"
        }
        "刷新未成功，原登录已保留。若授权已过期请重新扫码" => {
            "Refresh failed, keeping existing login"
        }
        "咪咕登录到期后请重新通过手机确认" => {
            "Confirm Migu login again on the phone"
        }
        "平台未完成授权，请在官方 App 检查登录状态后重新扫码" => {
            "Authorization incomplete, check the app and scan again"
        }
        "平台未能完成登录请求，请稍后重试" => {
            "Login request could not be completed"
        }
        "平台未返回有效二维码" => "Invalid QR code from provider",
        "平台登录信息不完整" => "Incomplete login data",
        "平台登录响应格式异常，请稍后重试" => "Invalid provider login response",
        "平台登录请求失败，请稍后重试" => "Provider login request failed",
        "平台登录连接超时，请检查服务器能否直连音乐平台" => {
            "Provider login connection timed out"
        }
        "收到的登录信息已过期，请重新登录" => "Login data already expired",
        "无法接收 QQ 音乐扫码状态，请检查服务器的 WebSocket 连接" => {
            "QQ Music QR status unavailable, check the WebSocket connection"
        }
        "无法读写 data.db" => "Cannot read or write data.db",
        "无法连接音乐平台，请检查服务器的网络和证书" => {
            "Provider connection failed, check network and certificates"
        }
        "此平台暂不支持扫码登录" => "QR login unavailable for this source",
        "汽水登录到期后请重新扫码" => "Qishui login expired, scan again",
        "登录平台不匹配" => "Login source mismatch",
        "请先在手机上确认登录" => "Confirm login on the phone first",
        "请确认使用本人的中国移动号码登录" => {
            "Mobile number ownership confirmation required"
        }
        "请输入 11 位中国移动手机号" => "Expected an 11-digit China Mobile number",
        "酷狗尚未登录" => "Kugou is not signed in",
        "QQ 歌词加密块不完整" => "Incomplete QQ lyrics block",
        "QQ 歌词编码无效" => "Invalid QQ lyrics encoding",
        "歌词解压失败" => "Lyrics decompression failed",
        "歌词解压超过大小限制" => "Decompressed lyrics exceed size limit",
        "不支持的登录操作" => "Unsupported login action",
        "已到期，请刷新或重新登录" => "Account expired, refresh or sign in again",
        "平台未启用" => "Source disabled",
        "服务繁忙" => "Service busy",
        "未配置授权续期服务" => "Renewal service not configured",
        "此平台未启用后台登录" => "Admin login disabled for this source",
        "此账号不支持登录检查" => "Login checks unavailable for this account",
        "此账号正在检查或续期" => "Account check or renewal in progress",
        "管理密钥无效" => "Invalid admin key",
        "此 IP 的后台登录已锁定" => "Admin login locked for this IP",
        "请先扫码登录" => "QR login required",
        "读取或校验配置失败，继续使用已有配置" => {
            "Configuration load or validation failed, keeping current settings"
        }
        "账号已暂停" => "Account paused",
        "账号已更新，请重新操作" => "Account changed, retry the operation",
        "账号忙，请稍后重试" => "Account busy, retry later",
        "账号操作不存在" => "Unknown account action",
        "账号服务未接受通知" => "Account service rejected notification",
        "重载任务失败" => "Reload task failed",
        "播放地址已过期，请重新取链" => "Playback URL expired, request a new one",
        "无法生成播放令牌" => "Failed to generate playback token",
        "汽水音频协议无效" => "Invalid Qishui audio protocol",
        "汽水音频地址无效" => "Invalid Qishui audio URL",
        "生成音频响应失败" => "Failed to build audio response",
        "酷我加密音频格式不受支持" => "Unsupported encrypted Kuwo audio format",
        "酷我音频协议无效" => "Invalid Kuwo audio protocol",
        "酷我音频地址无效" => "Invalid Kuwo audio URL",
        "音频解密任务失败" => "Audio decryption task failed",
        "音频解密结果不是有效 FLAC/OGG" => "Invalid FLAC or OGG after decryption",
        "音频解密队列已满" => "Audio decryption queue full",
        "songId 格式错误：kw/wy/qishui 为数字，kg 为 32 位 hash，tx/mg 为平台 ID" => {
            "Invalid songId for this source"
        }
        "不支持的 quality，可选 128k/320k/flac/flac24bit（hires 为别名）" => {
            "Unsupported quality, expected 128k, 320k, flac or flac24bit (hires)"
        }
        "不支持的 source，可选 kw/kg/tx/wy/mg/qishui" => {
            "Unsupported source, expected kw, kg, tx, wy, mg or qishui"
        }
        "本地校验：上游播放地址不是 HTTP(S) 地址" => {
            "Upstream playback URL must use HTTP(S)"
        }
        "本地校验：上游播放地址无效" => "Invalid upstream playback URL",
        "平台登录已失效，请重新授权" => "Provider login expired, sign in again",
        "平台要求验证，请在官方客户端完成验证" => {
            "Verification required in the official app"
        }
        "托管平台无法提供该歌曲或音质" => {
            "Track or quality unavailable from LX server"
        }
        "托管平台返回音质不符" => "LX server returned an unexpected quality",
        "托管服务拒绝请求，请检查服务状态和授权" => {
            "LX server rejected request, check service and authorization"
        }
        "托管服务未返回播放链接" => "LX server returned no playback URL",
        "托管服务请求失败" => "LX server request failed",
        "托管服务请求过多" => "LX server rate limit exceeded",
        "托管服务返回了过期链接" => "LX server returned an expired URL",
        "无效的托管服务响应" => "Invalid LX server response",
        "缺少 songmid" => "Missing songmid",
        "缺少托管配置" => "LX configuration missing",
        "平台响应超时" => "Provider timed out",
        "平台地址格式错误" => "Invalid provider URL",
        "平台已关闭" => "Source disabled",
        "平台无法提供该曲目、音质或资源" => "Track, quality or resource unavailable",
        "平台请求失败，请检查账号状态和上游服务" => {
            "Provider request failed, check account and upstream service"
        }
        "汽水当前使用平台标准音质，仅支持 128k 档位" => {
            "Qishui only supports 128k quality"
        }
        "QQ 数字 ID 超出范围" => "QQ numeric song ID out of range",
        _ if message.starts_with("本地大小限制：上游响应超过 ") => {
            if let Some(limit) = message
                .split_ascii_whitespace()
                .nth(1)
                .and_then(|s| s.parse::<usize>().ok())
            {
                return Cow::Owned(format!("Upstream response exceeds {limit} bytes"));
            }
            "Upstream response exceeds size limit"
        }
        _ if message.starts_with("请在 ") && message.ends_with(" 秒后再发起 SIM 登录") => {
            if let Some(delay) = message
                .split_ascii_whitespace()
                .nth(1)
                .and_then(|s| s.parse::<u64>().ok())
            {
                return Cow::Owned(format!("Retry SIM login in {delay} seconds"));
            }
            "SIM login cooldown"
        }
        _ if !message.is_empty() && message.is_ascii() => {
            return Cow::Owned(super::safe_text(message));
        }
        _ => error.status.canonical_reason().unwrap_or("Request failed"),
    };
    Cow::Borrowed(reason)
}
