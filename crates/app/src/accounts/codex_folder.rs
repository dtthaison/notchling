use notchling_engine::organizations::Organizations;
use notchling_locale as t;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderOwner {
    Anyone,
    Organization(String),
    Unknown,
}

impl FolderOwner {
    pub fn of(data_dir: &Path, home: &Path, folder: &str) -> FolderOwner {
        let view = Organizations::new(data_dir).with_home(home).view();
        if view.is_closed() {
            return FolderOwner::Unknown;
        }
        let found = view.folder_here(Path::new(folder), home);
        match found.folder {
            Some(_) => FolderOwner::Organization(found.organization),
            None => FolderOwner::Anyone,
        }
    }

    pub fn refuses(&self, account: Option<&str>) -> Option<&'static str> {
        match (self, account) {
            (FolderOwner::Unknown, _) | (_, None) => {
                Some(t::chat::codex_start_unknown_organization())
            }
            (FolderOwner::Anyone, Some(_)) => None,
            (FolderOwner::Organization(folder), Some(account)) => {
                (folder != account).then(t::chat::codex_start_other_organization)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::Scratch;

    #[test]
    fn a_folder_belongs_to_its_organization_and_an_unreadable_record_says_unknown() {
        let s = Scratch::new("codex-folder");
        let (data, home) = (s.path().join("data"), s.path().join("home"));
        let folder = s.path().join("work").join("acme");
        let inside = folder.join("app").to_string_lossy().into_owned();
        assert_eq!(FolderOwner::of(&data, &home, &inside), FolderOwner::Anyone);

        let organizations = Organizations::new(&data).with_home(&home);
        let acme = organizations.create("Acme", None, None).unwrap();
        let folders = [folder.to_string_lossy().into_owned()];
        organizations.set_folders(&acme, &folders).unwrap();
        let owner = FolderOwner::of(&data, &home, &inside);
        assert_eq!(owner, FolderOwner::Organization(acme.clone()));
        assert_eq!(owner.refuses(Some(&acme)), None);
        let other = Some(t::chat::codex_start_other_organization());
        assert_eq!(owner.refuses(Some("globex")), other);
        let unknown = Some(t::chat::codex_start_unknown_organization());
        assert_eq!(owner.refuses(None), unknown);

        let doc = notchling_engine::organizations::DOC;
        notchling_engine::store::put_doc(&data, doc, "not json").unwrap();
        let owner = FolderOwner::of(&data, &home, &inside);
        assert_eq!(owner, FolderOwner::Unknown);
        assert_eq!(owner.refuses(Some(&acme)), unknown);
    }
}
