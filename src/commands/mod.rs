pub mod agent;
pub mod bind;
pub mod channels;
pub mod chat;
pub mod circles;
pub mod claim;
pub mod disable;
pub mod done_cmd;
pub mod enable;
pub mod enter;
pub mod identity;
pub mod inbox;
pub mod init;
pub mod invite;
pub mod leave;
pub mod link;
pub mod member;
pub mod open;
pub mod overview;
pub mod proposals;
pub mod register;
pub mod release;
pub mod rendezvous;
pub mod runs;
pub mod say;
pub mod serve;
pub mod service;
pub mod session;
pub mod skills;
pub mod start;
pub mod status;
pub mod stop;
pub mod tasks;
pub mod unclaim;
pub mod update;
pub mod warden;
pub mod watch;
pub mod who;

pub fn daemon_root() -> String {
    let base = std::env::var("ENOXIAN_API")
        .or_else(|_| std::env::var("enoxian_API"))
        .unwrap_or_else(|_| "http://127.0.0.1:36521".to_string());
    base.trim_end_matches("/api").to_string()
}
