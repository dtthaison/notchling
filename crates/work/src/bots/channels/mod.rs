pub mod telegram;

pub const CHAT: &str = "chat";
pub const PHONE: &str = "phone";
pub const KINDS: &[&str] = &[CHAT, PHONE, telegram::ID];

pub trait Channel {
    type Incoming;
    type Media: ?Sized;
    type Error;

    fn id(&self) -> &'static str;
    fn send_text(&mut self, text: &str) -> Result<(), Self::Error>;
    fn send_media(&mut self, media: &Self::Media) -> Result<(), Self::Error>;
    fn receive(&mut self) -> Result<Self::Incoming, Self::Error>;
}
