//! What a person reads of notifications on this device: what the device itself does not let through, said once, and of
//! each network what is its own.
use ducktape_host::locale::{Phrase, Tongue, Words, phrase};

/// The device a shell runs on, by the word a person has for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Phone,
    Browser,
}

impl Kind {
    /// The heading where this device did not keep what notices need.
    pub(crate) fn kept_nothing(self, tongue: Tongue) -> Words {
        let (english, korean) = match self {
            Kind::Phone => (
                "Notifications could not be set up on this phone",
                "이 휴대폰에서 알림을 준비하지 못했습니다",
            ),
            Kind::Browser => (
                "Notifications could not be set up in this browser",
                "이 브라우저에서 알림을 준비하지 못했습니다",
            ),
        };
        tongue.says(english, korean)
    }

    pub(crate) fn offers_notices(self) -> [Phrase; 2] {
        match self {
            Kind::Phone => [
                phrase("Get notifications on this phone", "이 휴대폰에서 알림 받기"),
                phrase(
                    "Open this notice and allow them, and messages and approval requests come with Ducktape closed too.",
                    "이 알림을 눌러 허용하면, 앱을 닫아 두어도 메시지와 승인 요청이 옵니다.",
                ),
            ],
            Kind::Browser => [
                phrase(
                    "Get notifications in this browser",
                    "이 브라우저에서 알림 받기",
                ),
                phrase(
                    "Open this notice and allow them, and messages and approval requests come with the tab closed too.",
                    "이 알림을 눌러 허용하면, 탭을 닫아 두어도 메시지와 승인 요청이 옵니다.",
                ),
            ],
        }
    }
}

/// Whether one network's notices come to this device, as far as that network goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notices {
    /// The network holds this device's enrollment.
    On,
    /// Being asked for now.
    Setting,
    /// The network did not answer: asked again once the app is back in front.
    Waiting,
    /// This device's own store or key said no, in its own words, before the network was asked.
    Unkept(Phrase),
    Off(Off),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Off {
    /// The network runs no push, or chose no sender for it.
    NoPush,
    /// No provider reaches this device for it.
    NoAddress,
    /// This device's key is on no account there.
    NoAccount,
    /// The network said no in its own words, or this device keeps no key it was asked for as.
    Refused(Phrase),
}

/// What this device does not let through, whichever network sent it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The person turned notices off in the device's settings.
    Off,
    /// The person was not asked yet.
    Unasked,
}

impl Refusal {
    /// Its heading, what it means, and the words of the press that ends it.
    pub(crate) fn says(self, kind: Kind, tongue: Tongue) -> [Words; 3] {
        let (english, korean): ([&str; 3], [&str; 3]) = match (self, kind) {
            (Refusal::Off, Kind::Phone) => (
                [
                    "Ducktape notifications are off on this phone",
                    "No messages, approval requests or new versions from any network show here.",
                    "Open settings",
                ],
                [
                    "이 휴대폰에서 Ducktape 알림이 꺼져 있습니다",
                    "어느 네트워크의 메시지도, 승인 요청도, 새 버전 소식도 이 휴대폰에 뜨지 않습니다.",
                    "휴대폰 설정 열기",
                ],
            ),
            (Refusal::Off, Kind::Browser) => (
                [
                    "Ducktape notifications are off in this browser",
                    "Allow them in the browser's settings for this site, and messages and approval requests come with the tab closed too.",
                    "Open settings",
                ],
                [
                    "이 브라우저에서 Ducktape 알림이 꺼져 있습니다",
                    "브라우저의 이 사이트 설정에서 알림을 허용하면, 탭을 닫아 두어도 메시지와 승인 요청이 옵니다.",
                    "설정 열기",
                ],
            ),
            (Refusal::Unasked, Kind::Phone) => (
                [
                    "This phone has not allowed Ducktape notifications yet",
                    "Once allowed, messages, approval requests and new versions come with Ducktape closed too.",
                    "Allow",
                ],
                [
                    "이 휴대폰이 아직 Ducktape 알림을 허용하지 않았습니다",
                    "허용하면 앱을 닫아 두어도 메시지, 승인 요청, 새 버전 소식이 옵니다.",
                    "허용",
                ],
            ),
            (Refusal::Unasked, Kind::Browser) => (
                [
                    "This browser has not allowed Ducktape notifications yet",
                    "Once allowed, messages, approval requests and new versions come with the tab closed too.",
                    "Allow",
                ],
                [
                    "이 브라우저가 아직 Ducktape 알림을 허용하지 않았습니다",
                    "허용하면 탭을 닫아 두어도 메시지, 승인 요청, 새 버전 소식이 옵니다.",
                    "허용",
                ],
            ),
        };
        [0, 1, 2].map(|at| tongue.says(english[at], korean[at]))
    }
}

impl Notices {
    /// What keeps them from coming, or may, in a word, where a list has no room for the sentence.
    pub fn brief(&self, tongue: Tongue) -> Option<Words> {
        let (english, korean) = match self {
            Notices::On | Notices::Setting => return None,
            Notices::Waiting => ("Not answering", "응답하지 않습니다"),
            Notices::Unkept(_) | Notices::Off(_) => ("No notifications", "알림이 오지 않습니다"),
        };
        Some(tongue.says(english, korean))
    }

    /// Whether it is so whatever this device lets through: a browser that was not allowed has no address either.
    pub(crate) fn stands_alone(&self) -> bool {
        matches!(
            self,
            Notices::Off(Off::NoPush | Off::NoAccount | Off::Refused(_))
        )
    }

    pub fn says(&self, tongue: Tongue) -> Words {
        let (english, korean) = match self {
            Notices::On => ("Notifications come here", "알림이 옵니다"),
            Notices::Setting => ("Setting up notifications…", "알림을 준비하고 있습니다…"),
            Notices::Waiting => (
                "This network is not answering. Its notifications may not come until it does.",
                "이 네트워크가 지금 응답하지 않습니다. 다시 닿을 때까지 알림이 오지 않을 수 있습니다.",
            ),
            Notices::Unkept(said) => {
                let said = said.of(tongue);
                return tongue.says(
                    format!("Ducktape asks this device's secure storage again each time you open it. What it said: {said}"),
                    format!("앱을 다시 열 때마다 이 기기의 보안 저장소에 다시 요청합니다. 저장소가 한 말: {said}"),
                );
            }
            Notices::Off(Off::NoPush) => (
                "While Ducktape is closed, no notifications come from this network: it has no server that sends them. Whoever runs the network can add one.",
                "앱을 닫아 두면 이 네트워크의 메시지와 승인 요청은 알림으로 오지 않습니다. 이 네트워크에는 알림을 보내는 서버가 없습니다. 네트워크 관리자가 추가하면 옵니다.",
            ),
            Notices::Off(Off::NoAddress) => (
                "This network cannot send notifications to this device",
                "이 네트워크는 이 기기로 알림을 보낼 수 없습니다",
            ),
            Notices::Off(Off::NoAccount) => (
                "No notifications: this device is on no account of this network",
                "이 기기가 이 네트워크의 계정에 연결되지 않아 알림이 오지 않습니다",
            ),
            Notices::Off(Off::Refused(said)) => {
                let said = said.of(tongue);
                return tongue.says(
                    format!("Notifications could not be set up: {said}"),
                    format!("알림을 준비하지 못했습니다: {said}"),
                );
            }
        };
        tongue.says(english, korean)
    }
}
