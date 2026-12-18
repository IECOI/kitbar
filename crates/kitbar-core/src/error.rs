use kitbar_protocol::ipc::RpcError;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum KitbarError {
    #[error("无法解析 Kitbar 数据目录")]
    HomeDirUnavailable,

    #[error("清单校验失败: {0}")]
    InvalidManifest(#[from] kitbar_protocol::manifest::ManifestValidationError),

    #[error("系统未在团队清单中声明: {0}")]
    UnknownSystem(String),

    #[error("系统 {0} 尚未安装")]
    NotInstalled(String),

    #[error("系统 {0} 找不到可回滚的上一版本")]
    NoRollbackVersion(String),

    #[error("系统 {system_id} 不存在分支 \"{branch}\"")]
    UnknownBranch { system_id: String, branch: String },

    #[error("系统 {system_id} 未找到版本 \"{version}\"")]
    UnknownVersion { system_id: String, version: String },

    #[error("系统 {0} 当前平台 ({1}) 无可用构建产物")]
    UnsupportedPlatform(String, String),

    #[error("Registry 请求失败: {0}")]
    RegistryRequest(String),

    #[error("SHA256 校验失败（文件: {path}，期望: {expected}，实际: {actual}）")]
    ChecksumMismatch {
        path: String,
        expected: String,
        actual: String,
    },

    #[error("归档包含非法路径（存在路径穿越风险）: {0}")]
    UnsafeArchivePath(String),

    #[error("归档解压失败: {0}")]
    ArchiveExtract(String),

    #[error("初始化钩子执行失败 ({hook}): {detail}")]
    BootstrapFailed { hook: String, detail: String },

    #[error("端口 {port} 已被占用（服务 {system_id} 无法启动）")]
    PortInUse { system_id: String, port: u16 },

    #[error("服务进程管理异常: {0}")]
    Process(String),

    #[error("本地 IPC 通信异常: {0}")]
    Ipc(String),

    #[error("协议版本不兼容（期望 v{expected}，守护进程为 v{actual}）")]
    ProtocolMismatch { expected: u32, actual: u32 },

    #[error("守护进程已在运行中")]
    DaemonAlreadyRunning,

    #[error("IO 操作失败: {0}")]
    Io(#[from] std::io::Error),

    #[error("序列化或配置解析失败: {0}")]
    Codec(String),
}

impl KitbarError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::HomeDirUnavailable => "HOME_UNAVAILABLE",
            Self::InvalidManifest(_) => "INVALID_MANIFEST",
            Self::UnknownSystem(_) => "UNKNOWN_SYSTEM",
            Self::NotInstalled(_) => "NOT_INSTALLED",
            Self::NoRollbackVersion(_) => "NO_ROLLBACK_VERSION",
            Self::UnknownBranch { .. } => "UNKNOWN_BRANCH",
            Self::UnknownVersion { .. } => "UNKNOWN_VERSION",
            Self::UnsupportedPlatform(_, _) => "UNSUPPORTED_PLATFORM",
            Self::RegistryRequest(_) => "REGISTRY_REQUEST_FAILED",
            Self::ChecksumMismatch { .. } => "CHECKSUM_MISMATCH",
            Self::UnsafeArchivePath(_) => "UNSAFE_ARCHIVE_PATH",
            Self::ArchiveExtract(_) => "ARCHIVE_EXTRACT_FAILED",
            Self::BootstrapFailed { .. } => "BOOTSTRAP_FAILED",
            Self::PortInUse { .. } => "PORT_IN_USE",
            Self::Process(_) => "PROCESS_ERROR",
            Self::Ipc(_) => "IPC_ERROR",
            Self::ProtocolMismatch { .. } => "PROTOCOL_MISMATCH",
            Self::DaemonAlreadyRunning => "DAEMON_ALREADY_RUNNING",
            Self::Io(_) => "IO_ERROR",
            Self::Codec(_) => "CODEC_ERROR",
        }
    }

    pub fn user_hint(&self) -> String {
        match self {
            Self::HomeDirUnavailable => {
                "请检查系统用户目录环境变量或设置 KITBAR_HOME".into()
            }
            Self::InvalidManifest(_) => {
                "请通知系统维护者检查 Registry 中的 catalog.json / manifest.json 格式".into()
            }
            Self::UnknownSystem(_) => "请先点击右上角「同步」刷新团队清单".into(),
            Self::NotInstalled(_) => "请先同步并安装该系统后再执行启动或回滚".into(),
            Self::NoRollbackVersion(_) => {
                "本地仅保留了当前版本，暂无可供回滚的历史版本".into()
            }
            Self::UnknownBranch { branch, .. } => {
                format!("分支 \"{branch}\" 未在团队清单中声明，请先点击同步或查看可用分支列表")
            }
            Self::UnknownVersion { version, .. } => {
                format!("版本 \"{version}\" 未在远端清单与本地缓存中记录，请同步后重试")
            }
            Self::UnsupportedPlatform(_, plat) => {
                format!("当前平台 {plat} 尚未发布预编译产物，请联系团队补充构建")
            }
            Self::RegistryRequest(_) => {
                "请确认内网/VPN 连接正常，或在设置中核对 Registry 地址；已安装服务仍可离线运行"
                    .into()
            }
            Self::ChecksumMismatch { .. } => {
                "安装包校验失败，已自动清理损坏缓存，请重试同步/升级".into()
            }
            Self::UnsafeArchivePath(_) => {
                "检测到不安全的压缩包路径，已被安全策略拦截，请联系发布者重新打包".into()
            }
            Self::ArchiveExtract(_) => "安装包解压失败，请检查磁盘空间后重试".into(),
            Self::BootstrapFailed { .. } => {
                "初始化脚本执行失败，可打开系统详情查看日志并重试".into()
            }
            Self::PortInUse { port, .. } => {
                format!("端口 {port} 已被本机其他进程占用，请在「环境体检」中排查冲突进程")
            }
            Self::Process(_) => "请查看该系统的最近日志以定位启动失败原因".into(),
            Self::Ipc(_) => "与后台守护进程通信中断，请尝试重启 Kitbar".into(),
            Self::ProtocolMismatch { .. } => {
                "检测到旧版本后台守护进程，建议通过托盘「退出并停止全部服务」后重新打开".into()
            }
            Self::DaemonAlreadyRunning => "后台守护进程已经在运行".into(),
            Self::Io(_) => "请检查 ~/.kitbar 目录读写权限及磁盘剩余空间".into(),
            Self::Codec(_) => "请检查 ~/.kitbar/config.toml 语法是否正确".into(),
        }
    }

    pub fn to_rpc_error(&self) -> RpcError {
        RpcError {
            code: self.code().to_string(),
            message: self.to_string(),
            hint: Some(self.user_hint()),
        }
    }
}

pub type Result<T> = std::result::Result<T, KitbarError>;
