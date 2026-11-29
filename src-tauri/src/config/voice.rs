//! 语音：按住说话的识别和朗读
use super::*;

/// 语音（原型的 vcCfg）。识别用模型库里某个模型的接口地址和 Key，调它的 /audio/transcriptions
#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Voice {
    /// 识别语言：auto、zh（普通话）、en、yue（粤语）
    pub lang: String,
    /// 松开后：send 直接发送 / box 先放进输入框
    pub after: String,
    /// 朗读回复
    pub tts: bool,
    /// 用模型库里哪个模型的接口和 Key（编号，0 = 默认模型）
    pub model: u32,
    /// 识别模型名，例如 whisper-1、gpt-4o-mini-transcribe、whisper-large-v3、FunAudioLLM/SenseVoiceSmall
    pub stt: String,
    /// 识别引擎：system 系统自带（默认，免费）/ provider 用上面选的模型服务商
    pub engine: String,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            lang: "auto".into(),
            after: "send".into(),
            tts: false,
            model: 0,
            stt: "whisper-1".into(),
            engine: "system".into(),
        }
    }
}

impl Voice {
    pub fn normalized(mut self) -> Self {
        if !["auto", "zh", "en", "yue"].contains(&self.lang.as_str()) {
            self.lang = "auto".into();
        }
        if self.after != "box" {
            self.after = "send".into();
        }
        self.stt = self.stt.trim().to_string();
        if self.stt.is_empty() {
            self.stt = "whisper-1".into();
        }
        if self.engine != "provider" {
            self.engine = "system".into();
        }
        self
    }
}
