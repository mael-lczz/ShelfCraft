//! Agents IA : ce qu'ils ont le droit de faire, et ce qu'ils ont fait.

use crate::PhotoId;
use serde::{Deserialize, Serialize};

/// Ce que l'utilisateur permet aux agents. Chaque niveau comprend le précédent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    /// Chercher et voir.
    Read,
    /// Notes, mots-clés, collections : rien dans les fichiers photo.
    Marks,
    /// Aussi les fichiers, chaque fois avec un accord dans l'app.
    #[default]
    Full,
}

impl Access {
    pub const ALL: [Access; 3] = [Access::Read, Access::Marks, Access::Full];
    pub fn code(self) -> &'static str {
        ["read", "marks", "full"][self as usize]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ActState {
    #[default]
    Done,
    /// Attend l'accord de l'utilisateur.
    Waiting,
    Running,
    /// Arrêtée avant la fin.
    Stopped,
    Refused,
    Failed,
}

impl ActState {
    pub const ALL: [ActState; 6] = [ActState::Done, ActState::Waiting, ActState::Running, ActState::Stopped, ActState::Refused, ActState::Failed];
    pub fn code(self) -> &'static str {
        ["done", "waiting_for_user", "running", "stopped", "refused_by_user", "failed"][self as usize]
    }
    pub fn from_code(c: &str) -> ActState {
        ActState::ALL.into_iter().find(|s| s.code() == c).unwrap_or(ActState::Stopped)
    }
}

/// Une action d'un agent.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AgentAct {
    pub id: i64,
    /// Secondes depuis 1970, heure universelle.
    pub at: i64,
    /// Nom que l'agent se donne.
    pub agent: String,
    /// Une connexion d'un agent : ses actions s'annulent d'un bloc.
    pub session: String,
    pub tool: String,
    pub label: String,
    /// Photos concernées ; les premières seulement s'il y en a beaucoup.
    pub photos: Vec<PhotoId>,
    pub count: usize,
    pub state: ActState,
    pub error: Option<String>,
    /// Opération du journal, si des fichiers ont bougé ou changé.
    pub op: Option<i64>,
}
