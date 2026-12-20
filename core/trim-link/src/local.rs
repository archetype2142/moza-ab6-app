use trim_proto::Message;
use trim_sims::Sim;

/// The sims on this machine (Trim for Windows with the base on the PC).
pub struct Local {
    sims: Vec<Box<dyn Sim>>,
}

impl Local {
    /// Every sim this platform has (trim_sims::all()).
    pub fn new() -> Local {
        Local::with(trim_sims::all())
    }

    /// The given sims (tests).
    pub fn with(sims: Vec<Box<dyn Sim>>) -> Local {
        Local { sims }
    }
}

impl Default for Local {
    fn default() -> Self {
        Local::new()
    }
}

impl crate::Link for Local {
    fn poll(&mut self) -> Vec<Message> {
        let _ = &self.sims;
        todo!()
    }

    fn send(&mut self, _m: Message) {
        todo!()
    }
}
