//! Comprehensive macro expansion, hygiene, `#![no_implicit_prelude]`, raw identifier,
//! nested/optional/collection/generic type, `macro_rules!` `Delimiter::None`, and strict
//! Clippy compliance tests for `draki-contract`.

#![deny(warnings, clippy::all, clippy::pedantic)]

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::future::Future;
use std::sync::Arc;

use draki_contract::{draki_actions, draki_enum, draki_model};

/// Verifies `#[draki_enum]`, `#[draki_model]`, and `#[draki_actions]` expand cleanly inside a
/// `#![no_implicit_prelude]` module with hostile local type and `compile_error!` shadow decoys.
mod hostile_prelude {
    #![no_implicit_prelude]

    #[allow(dead_code)]
    pub struct String;
    #[allow(dead_code)]
    pub struct Vec;
    #[allow(dead_code)]
    pub struct Option;
    #[allow(dead_code)]
    pub struct Result;
    #[allow(dead_code)]
    pub struct Box;
    #[allow(dead_code)]
    pub struct Default;

    #[allow(unused_macros)]
    macro_rules! compile_error {
        ($($tt:tt)*) => {
            struct UnhygienicCompileErrorWasShadowed;
        };
    }

    #[::draki_contract::draki_enum]
    #[derive(
        ::core::fmt::Debug,
        ::core::clone::Clone,
        ::core::marker::Copy,
        ::core::cmp::PartialEq,
        ::core::cmp::Eq,
    )]
    pub enum HostileStage {
        Boot,
        Ready,
    }

    #[::draki_contract::draki_model]
    pub struct HostileModel {
        #[draki(toggle)]
        pub armed: ::core::primitive::bool,
        #[draki(set, toggle)]
        pub core_flag: ::core::primitive::bool,
        #[draki(set)]
        pub stage: HostileStage,
        #[draki(set)]
        pub note: ::core::option::Option<::std::string::String>,
        pub log:
            ::std::vec::Vec<::core::result::Result<::core::primitive::u32, ::std::string::String>>,
    }

    #[::draki_contract::draki_actions]
    impl HostileModel {
        #[draki(on_mount, then = "on_booted")]
        pub fn boot(&mut self) -> ::core::primitive::u32 {
            self.armed = true;
            7
        }

        pub fn on_booted(&mut self, code: ::core::primitive::u32) {
            self.core_flag = !self.core_flag;
            self.stage = HostileStage::Ready;
            self.log.push(::core::result::Result::Ok(code));
        }

        #[draki(on_plugin_event = "spark-host:note")]
        pub fn handle_note(&mut self, payload: ::std::string::String) {
            self.note = ::core::option::Option::Some(payload);
        }
    }
}

#[test]
fn hostile_no_implicit_prelude_expands_and_runs_without_shadowing() {
    let mut state = hostile_prelude::HostileModel {
        armed: false,
        core_flag: false,
        stage: hostile_prelude::HostileStage::Boot,
        note: None,
        log: Vec::new(),
    };
    let code = state.boot();
    state.on_booted(code);
    state.handle_note("isolated".to_string());

    assert!(state.armed);
    assert!(state.core_flag);
    assert_eq!(state.stage, hostile_prelude::HostileStage::Ready);
    assert_eq!(state.note.as_deref(), Some("isolated"));
    assert_eq!(state.log, vec![Ok(7)]);
}

const fn compute_discriminant<A, B>() -> isize {
    let _ = (core::mem::size_of::<A>(), core::mem::size_of::<B>());
    1 << 3
}

#[draki_enum]
#[repr(isize)]
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum r#enum {
    #[default]
    r#type = 1 << 0,
    r#match = { 1 + 1 },
    r#async = compute_discriminant::<u8, u16>(),
    r#return = 16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NestedEntry {
    pub id: u64,
    pub labels: Vec<String>,
}

pub type PluginJsonPayload = String;

#[draki_model]
#[allow(
    non_camel_case_types,
    unused_parens,
    clippy::struct_excessive_bools,
    clippy::type_complexity
)]
pub struct r#where {
    #[r#draki(r#set)]
    pub r#type: r#enum,
    #[draki(set)]
    /// Interleaved doc comment and attribute between split `#[draki(...)]` helper groups.
    #[cfg(not(target_arch = "nvptx64"))]
    #[r#draki(r#toggle)]
    pub r#match: bool,
    #[draki(toggle)]
    pub r#loop: (bool),
    #[draki(set)]
    pub r#in: Option<Option<Vec<NestedEntry>>>,
    #[draki(set)]
    pub r#let: BTreeMap<String, Option<Result<Vec<u8>, String>>>,
    pub buckets: HashMap<String, BTreeSet<r#enum>>,
    pub history: VecDeque<(Cow<'static, str>, Option<i64>)>,
    pub fixed_slots: [Option<NestedEntry>; 2],
    pub shared_tags: Arc<[String]>,
    pub projected: <Vec<String> as IntoIterator>::Item,
    pub mapper: Option<Box<dyn Fn(usize) -> Result<String, String> + Send + Sync>>,
}

impl Default for r#where {
    fn default() -> Self {
        Self {
            r#type: r#enum::default(),
            r#match: false,
            r#loop: false,
            r#in: None,
            r#let: BTreeMap::new(),
            buckets: HashMap::new(),
            history: VecDeque::new(),
            fixed_slots: [None, None],
            shared_tags: Arc::from([] as [String; 0]),
            projected: String::new(),
            mapper: None,
        }
    }
}

macro_rules! emit_impl_helper {
    ($method:ident, $val:expr) => {
        #[must_use]
        pub const fn $method(&self) -> u32 {
            $val
        }
    };
}

#[draki_actions]
impl r#where {
    pub const SHIFT_MASK: u32 = 1 << 5;
    pub const ORDER_OK: bool = 1 < 2;
    pub const SEED_ENTRY: NestedEntry = NestedEntry {
        id: 42,
        labels: Vec::new(),
    };

    emit_impl_helper!(magic_mask, Self::SHIFT_MASK);

    /// # Errors
    ///
    /// Returns an error if snapshot initialization fails.
    #[r#draki(r#on_mount, r#then = r#"r#async"#)]
    pub fn r#fn(&mut self) -> Result<NestedEntry, String> {
        self.r#match = !self.r#match;
        Ok(NestedEntry {
            id: u64::from(Self::SHIFT_MASK),
            labels: vec!["mounted".to_string()],
        })
    }

    pub fn r#async(&mut self, outcome: Result<NestedEntry, String>) {
        if let Ok(entry) = outcome {
            self.fixed_slots[0] = Some(entry.clone());
            self.r#in = Some(Some(vec![entry]));
        }
    }

    #[draki(
        then = "\x72\x23\u{72}eturn",
        on_plugin_event = "spark\
        -host:r#match"
    )]
    #[allow(clippy::needless_lifetimes)]
    pub fn r#mod<'a>(
        &'a mut self,
        payload: PluginJsonPayload,
    ) -> impl Future<Output = usize> + Send + 'static {
        self.projected.clone_from(&payload);
        async move { payload.len() }
    }

    #[draki(on_plugin_event = "spark-host:explicit-self")]
    #[allow(clippy::needless_arbitrary_self_type)]
    pub fn r#return(self: &mut Self, payload: String) {
        let len = payload.len();
        self.projected = payload;
        self.history
            .push_back((Cow::Borrowed("plugin"), i64::try_from(len).ok()));
        let mut set = BTreeSet::new();
        set.insert(r#enum::r#async);
        self.buckets.insert("active".to_string(), set);
        self.r#let
            .insert("bytes".to_string(), Some(Ok(vec![1, 2, 3])));
    }
}

#[test]
fn raw_identifiers_nested_collections_and_associated_items_work_end_to_end() {
    const { assert!(r#where::ORDER_OK) };
    let mut state = r#where {
        mapper: Some(Box::new(|n| Ok(format!("item-{n}")))),
        ..r#where::default()
    };
    assert_eq!(state.magic_mask(), 32);
    assert_eq!(r#where::SEED_ENTRY.id, 42);
    assert_eq!(r#enum::r#async as isize, 8);
    assert_eq!(r#enum::r#match as isize, 2);

    let mounted = state.r#fn();
    state.r#async(mounted);
    assert!(state.r#match);
    assert_eq!(state.fixed_slots[0].as_ref().map(|e| e.id), Some(32));
    assert_eq!(
        state.r#in.as_ref().and_then(Option::as_ref).map(Vec::len),
        Some(1),
    );

    // Poll single-step ready future without external async runtime.
    let fut = state.r#mod("hello-draki".to_string());
    let waker = core::task::Waker::noop();
    let mut cx = core::task::Context::from_waker(waker);
    let mut pinned = core::pin::pin!(fut);
    let core::task::Poll::Ready(len) = pinned.as_mut().poll(&mut cx) else {
        panic!("ready future must resolve immediately");
    };
    assert_eq!(len, 11);
    state.r#return("hello-draki".to_string());

    assert_eq!(state.projected, "hello-draki");
    assert_eq!(
        state.history.front(),
        Some(&(Cow::Borrowed("plugin"), Some(11)))
    );
    assert!(state.buckets["active"].contains(&r#enum::r#async));
    assert_eq!(state.r#let["bytes"], Some(Ok(vec![1, 2, 3])));
    assert_eq!(
        state.mapper.as_ref().map(|f| f(5)),
        Some(Ok("item-5".to_string())),
    );
}

#[draki_enum]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UninhabitedContractEnum {}

#[draki_model]
#[derive(Debug, Default, PartialEq, Eq)]
pub struct EmptyContractModel {}

#[draki_actions]
impl EmptyContractModel {}

#[draki_model]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenericEnvelope<'a, T, const N: usize>
where
    T: Clone,
{
    #[draki(set)]
    pub current: Option<T>,
    #[draki(toggle)]
    pub pinned: bool,
    pub label: &'a str,
    pub buffer: [Option<T>; N],
}

#[draki_actions]
impl<'a, T, const N: usize> GenericEnvelope<'a, T, N>
where
    T: Clone,
{
    #[draki(on_mount)]
    pub fn reset_pin(&mut self) {
        self.pinned = false;
    }

    pub fn snapshot(&self) -> (&'a str, usize) {
        (self.label, self.buffer.iter().flatten().count())
    }
}

pub trait HrtbSurface<'a> {
    fn label(&self, prefix: &'a str) -> String;
}

#[draki_actions]
impl dyn for<'a> HrtbSurface<'a> + '_ {
    #[must_use]
    pub fn call_default(&self) -> String {
        self.label("hrtb")
    }
}

struct ConcreteSurface;
impl<'a> HrtbSurface<'a> for ConcreteSurface {
    fn label(&self, prefix: &'a str) -> String {
        format!("{prefix}:ok")
    }
}

#[test]
fn empty_items_generic_models_and_hrtb_inherent_impls_compile_cleanly() {
    assert_eq!(core::mem::size_of::<UninhabitedContractEnum>(), 0);
    let empty = EmptyContractModel::default();
    assert_eq!(empty, EmptyContractModel {});

    let mut env = GenericEnvelope::<u32, 3> {
        current: Some(9),
        pinned: true,
        label: "slot",
        buffer: [Some(1), None, Some(3)],
    };
    env.reset_pin();
    assert!(!env.pinned);
    assert_eq!(env.snapshot(), ("slot", 2));

    let surface = ConcreteSurface;
    let dyn_surface: &dyn for<'a> HrtbSurface<'a> = &surface;
    assert_eq!(dyn_surface.call_default(), "hrtb:ok");
}

macro_rules! define_contract_via_metavars {
    (
        $vis:vis enum $ename:ident { $($variant:ident),+ $(,)? }
        $svis:vis struct $sname:ident {
            #[$fmeta:meta]
            $fvis:vis $fname:ident : $fty:ty,
            #[draki($fhelper:ident)]
            $bvis:vis $bname:ident : $bty:ty,
        }
        then = $cb:literal,
        event = $ev:literal
    ) => {
        #[draki_enum]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
        $vis enum $ename {
            #[default]
            $($variant),+
        }

        #[draki_model]
        #[derive(Debug, Default, PartialEq, Eq)]
        $svis struct $sname {
            #[$fmeta]
            $fvis $fname: $fty,
            #[draki($fhelper)]
            $bvis $bname: $bty,
        }

        #[draki_actions]
        impl $sname {
            #[draki(on_mount, then = $cb)]
            $svis fn start(&mut self) -> String {
                self.$bname = !self.$bname;
                "macro-ok".to_string()
            }

            $svis fn on_macro_done(&mut self, value: String) {
                self.$fname = Some(value);
            }

            #[draki(on_plugin_event = $ev)]
            $svis fn on_event(&mut self, msg: String) {
                self.$fname = Some(msg);
            }
        }
    };
}

macro_rules! passthrough_contract_item {
    ($it:item) => {
        #[draki_model]
        $it
    };
}

// Exercise empty `$vis:vis` (produces empty `Delimiter::None` groups before `enum`, `struct`, fields, and `fn`!)
define_contract_via_metavars! {
    enum PrivateMacroEnum { Idle, Active }
    struct PrivateMacroModel {
        #[draki(set)]
        message: Option<String>,
        #[draki(toggle)]
        enabled: bool,
    }
    then = "on_macro_done",
    event = "macro-plugin:fired"
}

passthrough_contract_item! {
    #[derive(Debug, Default, PartialEq, Eq)]
    pub struct WrappedItemModel {
        #[draki(set)]
        pub items: Vec<Option<String>>,
        #[draki(toggle)]
        pub ready: bool,
    }
}

#[test]
fn declarative_macro_rules_metavariable_delimiter_none_groups_expand_and_strip_cleanly() {
    let mut m = PrivateMacroModel::default();
    let mode = PrivateMacroEnum::default();
    assert_eq!(mode, PrivateMacroEnum::Idle);
    assert_ne!(mode, PrivateMacroEnum::Active);

    let out = m.start();
    m.on_macro_done(out);
    assert!(m.enabled);
    assert_eq!(m.message.as_deref(), Some("macro-ok"));

    m.on_event("from-plugin".to_string());
    assert_eq!(m.message.as_deref(), Some("from-plugin"));

    let wrapped = WrappedItemModel {
        items: vec![Some("ok".to_string()), None],
        ready: true,
    };
    assert_eq!(wrapped.items.len(), 2);
    assert!(wrapped.ready);
}
