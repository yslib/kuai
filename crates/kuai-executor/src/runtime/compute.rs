use kurt::{KuInstance, Vendor};
use std::sync::{Arc, Mutex, OnceLock};

/// Clone this handle to share one native instance across sessions.
#[derive(Clone)]
pub struct Compute(Arc<Source>);

enum Source {
    Instance(KuInstance),
    Lazy {
        vendor: Vendor,
        init: Mutex<()>,
        instance: OnceLock<KuInstance>,
    },
}

impl Compute {
    pub fn new(vendor: Vendor) -> Self {
        Self(Arc::new(Source::Lazy {
            vendor,
            init: Mutex::new(()),
            instance: OnceLock::new(),
        }))
    }

    pub fn from_instance(instance: KuInstance) -> Self {
        Self(Arc::new(Source::Instance(instance)))
    }

    pub(crate) fn instance(&self) -> Result<&KuInstance, String> {
        let (vendor, init, instance) = match self.0.as_ref() {
            Source::Instance(instance) => return Ok(instance),
            Source::Lazy {
                vendor,
                init,
                instance,
            } => (*vendor, init, instance),
        };
        if let Some(ready) = instance.get() {
            return Ok(ready);
        }
        // Kurt allows one live instance per vendor. Serialize only creation
        // and leave the cell empty after a transient failure.
        let _guard = init
            .lock()
            .map_err(|_| "vendor initialization lock poisoned")?;
        if let Some(ready) = instance.get() {
            return Ok(ready);
        }
        let ready = KuInstance::new(vendor)
            .map_err(|cause| format!("could not initialize {vendor:?} vendor: {cause}"))?;
        Ok(instance.get_or_init(|| ready))
    }
}
