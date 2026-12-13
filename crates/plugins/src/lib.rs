//! Third-party receive modules as WebAssembly. A plugin gets audio samples and
//! can return text. It may import nothing, so it has no files, network,
//! devices, clock or transmit; CPU (fuel) and memory are capped per block.
//! See sdk/README.md.

use shackstack_domain::module::*;
use std::path::Path;
use wasmi::{Config, Engine, Linker, Memory, Module, Store, StoreLimits, StoreLimitsBuilder, TypedFunc};

const MEMORY_LIMIT: usize = 16 * 1024 * 1024;
/// Roughly tens of millions of instructions per block.
const FUEL_PER_BLOCK: u64 = 20_000_000;
const MAX_TEXT: usize = 2_000;

#[derive(serde::Deserialize)]
struct Descriptor {
    id: String,
    name: String,
    version: String,
    host_api: String,
    license: String,
    description: String,
    /// `.wasm` or `.wat` file beside the descriptor.
    entry: String,
}

pub struct PluginProvider {
    manifest: ModuleManifest,
    engine: Engine,
    module: Module,
}

struct Instance {
    store: Store<StoreLimits>,
    memory: Memory,
    process: TypedFunc<(i32, i32), i32>,
    input: usize,
    output: usize,
    capacity: usize,
}

impl PluginProvider {
    /// Reads `plugin.json` in `dir` and checks the module without running it.
    pub fn load(dir: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(dir.join("plugin.json")).map_err(|e| e.to_string())?;
        let d: Descriptor = serde_json::from_str(&text).map_err(|e| format!("plugin.json: {e}"))?;
        if d.entry.contains(['/', '\\']) || d.entry.starts_with('.') {
            return Err("entry must be a file name in the plugin folder".into());
        }
        let bytes = std::fs::read(dir.join(&d.entry)).map_err(|e| e.to_string())?;
        let mut config = Config::default();
        config.consume_fuel(true);
        let engine = Engine::new(&config);
        let module = Module::new(&engine, &bytes).map_err(|e| format!("bad module: {e}"))?;
        if let Some(import) = module.imports().next() {
            return Err(format!(
                "plugins may not import anything (found {}.{})",
                import.module(),
                import.name()
            ));
        }
        let mut manifest =
            ModuleManifest::receive(&d.id, &d.name, "Plugins", &d.description, ViewKind::Transcript);
        manifest.version = d.version;
        manifest.host_api = d.host_api;
        manifest.license = d.license;
        manifest.entry_point = d.entry;
        Ok(Self { manifest, engine, module })
    }

    fn instantiate(&self) -> Result<Instance, String> {
        let limits = StoreLimitsBuilder::new().memory_size(MEMORY_LIMIT).instances(1).build();
        let mut store = Store::new(&self.engine, limits);
        store.limiter(|limits| limits);
        store.set_fuel(FUEL_PER_BLOCK).map_err(|e| e.to_string())?;
        let instance = Linker::new(&self.engine)
            .instantiate_and_start(&mut store, &self.module)
            .map_err(|e| format!("cannot start: {e}"))?;
        let memory = instance.get_memory(&store, "memory").ok_or("no exported memory")?;
        let mut number = |name: &str| -> Result<usize, String> {
            let f = instance.get_typed_func::<(), i32>(&store, name).map_err(|e| format!("{name}: {e}"))?;
            let v = f.call(&mut store, ()).map_err(|e| format!("{name}: {e}"))?;
            usize::try_from(v).map_err(|_| format!("{name} returned a negative value"))
        };
        let (input, output, capacity) =
            (number("shackstack_input")?, number("shackstack_output")?, number("shackstack_capacity")?);
        let process = instance
            .get_typed_func::<(i32, i32), i32>(&store, "shackstack_process")
            .map_err(|e| format!("shackstack_process: {e}"))?;
        let size = memory.data_size(&store);
        let fits = capacity > 0
            && capacity <= 65_536
            && input.checked_add(capacity * 4).is_some_and(|end| end <= size)
            && output < size;
        if !fits {
            return Err("buffers do not fit in the plugin's memory".into());
        }
        Ok(Instance { store, memory, process, input, output, capacity })
    }
}

impl ModeProvider for PluginProvider {
    fn manifest(&self) -> ModuleManifest {
        self.manifest.clone()
    }

    fn create(&self, config: SessionConfig, sink: Sink) -> Result<Box<dyn ModeSession>, ModuleError> {
        let instance = self.instantiate().map_err(ModuleError)?;
        Ok(Box::new(Session { instance, rate: config.sample_rate, sink, fault: None }))
    }
}

struct Session {
    instance: Instance,
    rate: u32,
    sink: Sink,
    fault: Option<String>,
}

impl Session {
    fn block(&mut self, samples: &[f32]) -> Result<Option<String>, String> {
        let i = &mut self.instance;
        let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        i.memory.write(&mut i.store, i.input, &bytes).map_err(|e| e.to_string())?;
        i.store.set_fuel(FUEL_PER_BLOCK).map_err(|e| e.to_string())?;
        let length = i
            .process
            .call(&mut i.store, (samples.len() as i32, self.rate as i32))
            .map_err(|e| format!("stopped: {e}"))?;
        let length = usize::try_from(length).map_err(|_| "negative text length")?.min(MAX_TEXT);
        if length == 0 {
            return Ok(None);
        }
        let mut text = vec![0u8; length];
        i.memory.read(&i.store, i.output, &mut text).map_err(|_| "text outside memory")?;
        // Plugin output is untrusted: strip control characters other than newline.
        let text = String::from_utf8_lossy(&text).chars().filter(|c| !c.is_control() || *c == '\n').collect();
        Ok(Some(text))
    }
}

impl ModeSession for Session {
    fn process(&mut self, samples: &[f32], start_s: f64) {
        for (n, chunk) in samples.chunks(self.instance.capacity).enumerate() {
            if self.fault.is_some() {
                return;
            }
            match self.block(chunk) {
                Ok(Some(text)) => {
                    let at = start_s + (n * self.instance.capacity) as f64 / f64::from(self.rate);
                    self.sink.emit(at, Output::Text { text });
                }
                Ok(None) => {}
                Err(e) => self.fault = Some(e),
            }
        }
    }

    fn set_analysis_frequency(&mut self, _hz: f64) {}

    fn fault(&self) -> Option<String> {
        self.fault.clone()
    }
}

/// Loads every plugin folder under `dir`. Broken ones are reported, not fatal.
pub fn discover(dir: &Path) -> (Vec<PluginProvider>, Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return Default::default() };
    let mut folders: Vec<_> = entries.filter_map(|e| Some(e.ok()?.path())).filter(|p| p.is_dir()).collect();
    folders.sort();
    let (mut good, mut bad) = (Vec::new(), Vec::new());
    for folder in folders {
        match PluginProvider::load(&folder) {
            Ok(p) => good.push(p),
            Err(e) => bad.push(format!("{}: {e}", folder.display())),
        }
    }
    (good, bad)
}
