//! The models on a machine, which its hive has

use anyhow::{bail, Result};
use rbee_contract::{resolve, HiveOperation, ModelInfo, ModelList, ModelState, NoSingleModel};
use std::future::Future;

use crate::job::{self, hive_client};
use crate::Tell;

pub(crate) async fn list(machine: &str) -> Result<ModelList> {
    job::result(&hive_client(machine)?, &HiveOperation::ModelList).await
}

/// The model that `id` means there
pub(crate) async fn get(machine: &str, id: &str) -> Result<ModelInfo> {
    pick(list(machine).await?, id, machine)
}

/// Download a model. The download ends when `cancelled` completes.
pub(crate) async fn download(
    machine: &str,
    model: String,
    cancelled: impl Future<Output = ()>,
    tell: Tell<'_>,
) -> Result<ModelInfo> {
    job::follow(&hive_client(machine)?, &HiveOperation::ModelDownload { model }, cancelled, tell).await
}

pub(crate) async fn remove(machine: &str, id: String) -> Result<()> {
    job::result(&hive_client(machine)?, &HiveOperation::ModelDelete { id }).await
}

fn pick(models: ModelList, id: &str, machine: &str) -> Result<ModelInfo> {
    let ids = |partial| {
        let listed = models.models.iter().filter(move |model| partial || model.state != ModelState::Partial);
        listed.map(|model| model.id.as_str())
    };
    // The part of another file does not make it unclear which model is meant.
    let found = match resolve(id, ids(false)).or_else(|_| resolve(id, ids(true))) {
        Ok(found) => found.to_string(),
        Err(NoSingleModel::NotFound) => bail!("Model '{id}' is not on '{machine}'"),
        Err(NoSingleModel::Several(files)) => {
            bail!("Several files of '{id}' are on '{machine}'. Ask for one of: {}", files.join(", "))
        }
    };
    Ok(models.models.into_iter().find(|model| model.id == found).expect("it is one of them"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn get_gives_the_model_that_is_meant() {
        let model = |id: &str| ModelInfo {
            id: id.into(),
            name: String::new(),
            size: 1,
            state: ModelState::Ready,
            percent: None,
            job_id: None,
            used_by: vec![],
        };
        let get = |id| pick(ModelList { models: ["a/b:x", "a/b:y", "a/c:x"].map(model).into() }, id, "gpu");
        assert_eq!(get("hf:a/c").unwrap().id, "a/c:x");
        assert_eq!(get("a/b:y").unwrap().id, "a/b:y");
        assert!(get("a/b").unwrap_err().to_string().ends_with("are on 'gpu'. Ask for one of: a/b:x, a/b:y"));
        let mut models = ["a/b:x", "a/b:y"].map(model);
        models[0].state = ModelState::Partial;
        let get_with_a_part = |id| pick(ModelList { models: models.clone().into() }, id, "gpu").unwrap().id;
        assert_eq!((get_with_a_part("a/b"), get_with_a_part("a/b:x")), ("a/b:y".into(), "a/b:x".into()));
        assert!(get("a/d").unwrap_err().to_string().contains("'a/d' is not on 'gpu'"));
    }
}
