//! Mock backend with the prototype's synthetic data (`mock-state.json`: crew "Sunday Diggers",
//! one world being played, one stopped responding, one arriving, one with two versions, ...).
//! Actions change the state and push it to the window, so every screen can be seen.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use dts_api::*;

const STATE_JSON: &str = include_str!("../mock-state.json");

pub struct MockBackend {
    state: Mutex<AppState>,
    sink: Arc<dyn EventSink>,
    counter: Mutex<u32>,
}

impl MockBackend {
    pub fn new(sink: Arc<dyn EventSink>) -> Self {
        let state: AppState = serde_json::from_str(STATE_JSON).expect("mock-state.json matches AppState");
        Self { state: Mutex::new(state), sink, counter: Mutex::new(0) }
    }

    fn next(&self) -> u32 {
        let mut c = self.counter.lock().unwrap();
        *c += 1;
        *c
    }

    /// Changes the state, then pushes it. The closure may fail; then nothing is pushed.
    fn change<T>(&self, f: impl FnOnce(&mut AppState) -> Result<T, ActionError>) -> Result<T, ActionError> {
        let (out, snapshot) = {
            let mut st = self.state.lock().unwrap();
            let out = f(&mut st)?;
            (out, st.clone())
        };
        self.sink.state(&snapshot);
        Ok(out)
    }

    fn progress(&self, op: &str, step: &str, fraction: f32) {
        self.sink.progress(&Progress { op: op.into(), step: step.into(), fraction });
    }
}

fn world_mut<'a>(st: &'a mut AppState, id: &str) -> Result<&'a mut WorldView, ActionError> {
    st.worlds.iter_mut().find(|w| w.world == id).ok_or_else(|| ActionError::Other("unknown world".into()))
}

fn crew_mut<'a>(st: &'a mut AppState, id: &str) -> Result<&'a mut CrewView, ActionError> {
    st.crews.iter_mut().find(|c| c.crew == id).ok_or_else(|| ActionError::Other("unknown crew".into()))
}

fn slug(name: &str) -> String {
    name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect::<String>().trim_matches('-').to_string()
}

fn me_member(st: &AppState) -> MemberView {
    MemberView {
        device: st.device.clone(),
        name: st.me.clone(),
        is_me: true,
        manager: true,
        online: true,
        last_seen: None,
        platform: "windows".into(),
        game_version: st.game.version.clone(),
        update_waiting: false,
        mods: st.game.mods.clone(),
        playing: None,
    }
}

#[async_trait]
impl Backend for MockBackend {
    async fn get_state(&self) -> AppState {
        self.state.lock().unwrap().clone()
    }

    async fn rename_world(&self, world: &str, name: &str) -> Result<(), ActionError> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 60 {
            return Err(ActionError::Other("name must be 1 to 60 characters".into()));
        }
        self.change(|st| {
            let w = world_mut(st, world)?;
            w.name = name.to_string();
            w.name_is_suggested = false;
            Ok(())
        })
    }

    async fn share_world(&self, world: &str, crew: &str) -> Result<(), ActionError> {
        self.change(|st| {
            let w = world_mut(st, world)?;
            w.shared = true;
            w.crew = Some(crew.to_string());
            w.state = WorldState::Sending { fraction: 0.1 };
            Ok(())
        })?;
        // The upload "finishes" after a moment; the command returns then, the window already shows "Sending".
        let id = world.to_string();
        tokio::time::sleep(Duration::from_millis(1800)).await;
        let this_state = &self.state;
        let snap = {
            let mut st = this_state.lock().unwrap();
            if let Some(w) = st.worlds.iter_mut().find(|w| w.world == id) {
                if matches!(w.state, WorldState::Sending { .. }) {
                    w.state = WorldState::UpToDate;
                }
            }
            st.clone()
        };
        self.sink.state(&snap);
        Ok(())
    }

    async fn stop_sharing(&self, world: &str) -> Result<(), ActionError> {
        self.change(|st| {
            let w = world_mut(st, world)?;
            w.shared = false;
            w.crew = None;
            w.state = WorldState::OnlyHere;
            Ok(())
        })
    }

    async fn remove_world(&self, world: &str) -> Result<(), ActionError> {
        self.change(|st| {
            if !matches!(world_mut(st, world)?.state, WorldState::DeletedInGame) {
                return Err(ActionError::NotAllowed);
            }
            st.worlds.retain(|w| w.world != world);
            Ok(())
        })
    }

    async fn restore_version(&self, world: &str, version: &str) -> Result<(), ActionError> {
        let n = self.next();
        self.change(|st| {
            let w = world_mut(st, world)?;
            let v = w.versions.iter().find(|v| v.id == version).cloned().ok_or_else(|| ActionError::Other("version missing".into()))?;
            let mut copy = w.clone();
            copy.world = format!("{}-restored-{}", w.world, n);
            copy.name = format!("{} (earlier version)", w.name);
            copy.name_is_suggested = false;
            copy.shared = false;
            copy.crew = None;
            copy.slot = None;
            copy.state = WorldState::OnlyHere;
            copy.fork = None;
            copy.last_played = Some(Played { at: v.at.clone(), by: v.by.clone().unwrap_or_default(), with: v.with.clone(), hosted: false });
            copy.play_ticks = v.play_ticks;
            copy.versions = vec![VersionView { current: true, on_this_pc: true, in_crew: false, ..v }];
            let at = st.worlds.iter().position(|x| x.world == world).map(|i| i + 1).unwrap_or(st.worlds.len());
            st.worlds.insert(at, copy);
            Ok(())
        })
    }

    async fn take_over(&self, world: &str) -> Result<(), ActionError> {
        self.change(|st| {
            let w = world_mut(st, world)?;
            if !matches!(w.state, WorldState::StoppedResponding { .. }) {
                return Err(ActionError::NotAllowed);
            }
            w.state = WorldState::YouArePlaying;
            Ok(())
        })
    }

    async fn send_now(&self, world: &str) -> Result<(), ActionError> {
        self.change(|st| {
            let w = world_mut(st, world)?;
            if matches!(w.state, WorldState::StorageFull { .. } | WorldState::SendFailed { .. }) {
                w.state = WorldState::Sending { fraction: 0.1 };
            }
            Ok(())
        })
    }

    async fn retry_storage_update(&self, crew: &str) -> Result<(), ActionError> {
        self.change(|st| {
            crew_mut(st, crew)?.storage_update_failed = None;
            Ok(())
        })
    }

    async fn choose_version(&self, world: &str, head: &str) -> Result<(), ActionError> {
        self.change(|st| {
            let w = world_mut(st, world)?;
            let fork = w.fork.take().ok_or_else(|| ActionError::Other("no fork".into()))?;
            if !fork.heads.iter().any(|h| h.id == head) {
                w.fork = Some(fork);
                return Err(ActionError::Other("unknown version".into()));
            }
            for v in w.versions.iter_mut() {
                v.current = v.id == head;
            }
            w.state = WorldState::UpToDate;
            Ok(())
        })
    }

    async fn create_crew_cloudflare(&self, name: &str, api_token: &str) -> Result<String, ActionError> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 40 {
            return Err(ActionError::Other("name must be 1 to 40 characters".into()));
        }
        // Development switches: a token that is "bad", "noperm" or "fail" fails like the real thing.
        match api_token.trim() {
            "" | "bad" => return Err(ActionError::Other("cloudflare_bad_token".into())),
            "noperm" => return Err(ActionError::Other("cloudflare_missing_permission:Workers Scripts Edit".into())),
            "slow" => return Err(ActionError::Other("cloudflare_not_answering".into())),
            "fail" => return Err(StoreError::Network.into()),
            _ => {}
        }
        for (step, fraction) in [("checking_token", 0.1), ("uploading", 0.35), ("starting", 0.65), ("ready", 0.95)] {
            self.progress("create_crew", step, fraction);
            tokio::time::sleep(Duration::from_millis(900)).await;
        }
        self.progress("create_crew", "ready", 1.0);
        let id = format!("{}-{}", slug(name), self.next());
        let link = format!("dirttown-sync://join/cf/{}.example.workers.dev#k7Qp2vXe9LmR4tZa", slug(name));
        self.change(|st| {
            let me = me_member(st);
            st.crews.push(CrewView {
                crew: id,
                name: name.to_string(),
                kind: StoreKind::Cloudflare,
                me_manager: true,
                members: vec![me],
                differences: vec![],
                invite_link: Some(link.clone()),
                storage: None,
                storage_update_failed: None,
            });
            Ok(())
        })?;
        Ok(link)
    }

    async fn create_crew_folder(&self, name: &str, folder: &str) -> Result<String, ActionError> {
        let name = name.trim();
        if name.is_empty() || folder.trim().is_empty() {
            return Err(ActionError::Other("name and folder are needed".into()));
        }
        let id = format!("{}-{}", slug(name), self.next());
        let link = format!("dirttown-sync://join/folder?path={}#k7Qp2vXe9LmR4tZa", slug(folder));
        self.change(|st| {
            let me = me_member(st);
            st.crews.push(CrewView {
                crew: id,
                name: name.to_string(),
                kind: StoreKind::Folder,
                me_manager: true,
                members: vec![me],
                differences: vec![],
                invite_link: Some(link.clone()),
                storage: None,
                storage_update_failed: None,
            });
            Ok(())
        })?;
        Ok(link)
    }

    async fn preview_join(&self, link: &str) -> Result<JoinPreview, ActionError> {
        let link = link.trim();
        if !link.contains("join") {
            return Err(ActionError::BadLink);
        }
        if link.contains("expired") {
            return Err(StoreError::Unauthorized.into());
        }
        if link.contains("offline") {
            return Err(StoreError::Network.into());
        }
        Ok(JoinPreview {
            crew_name: "Weekend Builders".into(),
            members: ["Frieda", "Jonas", "Mira"].iter().map(|s| s.to_string()).collect(),
            worlds: 3,
        })
    }

    async fn join_crew(&self, link: &str) -> Result<(), ActionError> {
        let preview = self.preview_join(link).await?;
        let id = format!("{}-{}", slug(&preview.crew_name), self.next());
        self.change(|st| {
            if st.crews.iter().any(|c| c.name == preview.crew_name) {
                return Err(ActionError::Other("already in this crew".into()));
            }
            let mut members: Vec<MemberView> = preview
                .members
                .iter()
                .enumerate()
                .map(|(i, n)| MemberView {
                    device: format!("{}-pc", slug(n)),
                    name: n.clone(),
                    is_me: false,
                    manager: i == 0,
                    online: i == 1,
                    last_seen: None,
                    platform: "windows".into(),
                    game_version: st.game.version.clone(),
                    update_waiting: false,
                    mods: st.game.mods.clone(),
                    playing: None,
                })
                .collect();
            let mut me = me_member(st);
            me.manager = false;
            members.push(me);
            st.crews.push(CrewView {
                crew: id,
                name: preview.crew_name.clone(),
                kind: StoreKind::Cloudflare,
                me_manager: false,
                members,
                differences: vec![],
                invite_link: None,
                storage: None,
                storage_update_failed: None,
            });
            Ok(())
        })
    }

    async fn leave_crew(&self, crew: &str) -> Result<(), ActionError> {
        self.change(|st| {
            crew_mut(st, crew)?;
            st.crews.retain(|c| c.crew != crew);
            for w in st.worlds.iter_mut().filter(|w| w.crew.as_deref() == Some(crew)) {
                w.shared = false;
                w.crew = None;
                w.state = WorldState::OnlyHere;
                w.fork = None;
            }
            Ok(())
        })
    }

    async fn renew_invite(&self, crew: &str) -> Result<String, ActionError> {
        let n = self.next();
        self.change(|st| {
            let c = crew_mut(st, crew)?;
            if !c.me_manager {
                return Err(ActionError::NotAllowed);
            }
            let link = format!("dirttown-sync://join/cf/{}.example.workers.dev#n{}Rz4mWq8LxK2vYb", slug(&c.name), n);
            c.invite_link = Some(link.clone());
            Ok(link)
        })
    }

    async fn make_manager(&self, crew: &str, device: &str) -> Result<(), ActionError> {
        self.change(|st| {
            let c = crew_mut(st, crew)?;
            if !c.me_manager {
                return Err(ActionError::NotAllowed);
            }
            let m = c.members.iter_mut().find(|m| m.device == device).ok_or_else(|| ActionError::Other("unknown member".into()))?;
            m.manager = true;
            Ok(())
        })
    }

    async fn step_down(&self, crew: &str) -> Result<(), ActionError> {
        self.change(|st| {
            let me = st.device.clone();
            let c = crew_mut(st, crew)?;
            if c.members.iter().filter(|m| m.manager).count() < 2 {
                return Err(ActionError::NotAllowed);
            }
            if let Some(m) = c.members.iter_mut().find(|m| m.device == me) {
                m.manager = false;
            }
            c.me_manager = false;
            c.invite_link = None;
            Ok(())
        })
    }

    async fn remove_member(&self, crew: &str, device: &str) -> Result<(), ActionError> {
        self.change(|st| {
            let c = crew_mut(st, crew)?;
            if !c.me_manager {
                return Err(ActionError::NotAllowed);
            }
            let m = c.members.iter().find(|m| m.device == device).ok_or_else(|| ActionError::Other("unknown member".into()))?;
            if m.is_me || (m.manager && c.members.iter().filter(|m| m.manager).count() < 2) {
                return Err(ActionError::NotAllowed);
            }
            c.members.retain(|m| m.device != device);
            c.differences.retain(|d| diff_device(d) != device);
            Ok(())
        })
    }

    async fn dismiss_notice(&self, id: &str) -> Result<(), ActionError> {
        self.change(|st| {
            st.notices.retain(|n| n.id != id);
            Ok(())
        })
    }

    async fn set_settings(&self, settings: Settings) -> Result<(), ActionError> {
        self.change(|st| {
            st.settings = settings;
            Ok(())
        })
    }
}

fn diff_device(d: &Difference) -> &str {
    match d {
        Difference::UpdateWaiting { device, .. }
        | Difference::OlderGame { device, .. }
        | Difference::MissingMod { device, .. }
        | Difference::OtherModVersion { device, .. } => device,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NullSink;
    impl EventSink for NullSink {
        fn state(&self, _: &AppState) {}
        fn notice(&self, _: &Notice) {}
        fn progress(&self, _: &Progress) {}
    }

    fn mock() -> MockBackend {
        MockBackend::new(Arc::new(NullSink))
    }

    #[tokio::test]
    async fn state_has_the_prototype_crew_and_a_world_in_each_state() {
        let st = mock().get_state().await;
        assert_eq!(st.crews[0].name, "Sunday Diggers");
        let has = |f: fn(&WorldState) -> bool| st.worlds.iter().any(|w| f(&w.state));
        assert!(has(|s| matches!(s, WorldState::Playing { .. })));
        assert!(has(|s| matches!(s, WorldState::StoppedResponding { .. })));
        assert!(has(|s| matches!(s, WorldState::Receiving { .. })));
        assert!(has(|s| matches!(s, WorldState::TwoVersions)));
        assert!(has(|s| matches!(s, WorldState::DeletedInGame)));
        assert!(has(|s| matches!(s, WorldState::TooLarge { .. })));
    }

    #[tokio::test]
    async fn only_a_deleted_world_can_be_removed() {
        let m = mock();
        assert!(m.remove_world("w-sand").await.is_err());
        m.remove_world("w-gone").await.unwrap();
        assert!(m.get_state().await.worlds.iter().all(|w| w.world != "w-gone"));
    }

    #[tokio::test]
    async fn a_save_that_could_not_be_sent_is_sent_again_with_try_now() {
        let m = mock();
        let state = |w: &'static str| futures_state(&m, w);
        assert!(matches!(state("w-quarry").await, WorldState::TooLarge { limit_mib: 200, .. }));
        m.change(|st| {
            world_mut(st, "w-road")?.state = WorldState::StorageFull { retry_at: "2026-12-13T10:30:00Z".into() };
            Ok(())
        })
        .unwrap();
        m.send_now("w-road").await.unwrap();
        assert!(matches!(state("w-road").await, WorldState::Sending { .. }));
        // too large: "Try now" can't help; it stays
        m.send_now("w-quarry").await.unwrap();
        assert!(matches!(state("w-quarry").await, WorldState::TooLarge { .. }));
    }

    async fn futures_state(m: &MockBackend, w: &str) -> WorldState {
        m.get_state().await.worlds.into_iter().find(|x| x.world == w).unwrap().state
    }

    #[tokio::test]
    async fn take_over_and_choose_version_change_the_state() {
        let m = mock();
        m.take_over("w-mill").await.unwrap();
        m.choose_version("w-cabin", "cabin-2").await.unwrap();
        let st = m.get_state().await;
        let state = |id: &str| st.worlds.iter().find(|w| w.world == id).unwrap().state.clone();
        assert!(matches!(state("w-mill"), WorldState::YouArePlaying));
        assert!(matches!(state("w-cabin"), WorldState::UpToDate));
        assert!(m.take_over("w-sand").await.is_err());
    }

    #[tokio::test]
    async fn a_manager_can_step_down_while_another_remains_but_the_last_cannot() {
        let m = mock();
        m.step_down("sunday-diggers").await.unwrap(); // Paul steps down, Anna remains
        let st = m.get_state().await;
        assert!(!st.crews[0].me_manager && st.crews[0].invite_link.is_none());
        assert!(m.make_manager("sunday-diggers", "ben-pc").await.is_err(), "no longer a manager");
        assert!(m.step_down("sunday-diggers").await.is_err(), "Anna is the last manager");
    }

    #[tokio::test]
    async fn join_needs_a_readable_link() {
        let m = mock();
        assert!(matches!(m.preview_join("hello").await, Err(ActionError::BadLink)));
        assert_eq!(m.preview_join("https://x.example/join#cf.a.b").await.unwrap().crew_name, "Weekend Builders");
    }
}
