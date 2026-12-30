// SPDX-License-Identifier: MPL-2.0

#![feature(proc_macro_diagnostic)]

mod default_projection;
mod element;
mod metadata;
mod parsing_utils;
mod select;
mod trace_methods;
mod trace_structured_data;
mod tuple_serialize;

use crate::trace_methods::ImplOptions;
mod ostd_error_impl;

use proc_macro::{Diagnostic, Level, Span, TokenStream};
use quote::quote;
use rand::{Rng, distr::Alphanumeric};
use syn::{Expr, Ident, Item, ItemFn, parse_macro_input};

/// Derives a projection that recursively projects fields using `DefaultProjection`.
///
/// Projection can be controlled using `#[projection(options...)]` attributes on the fields.
/// The options can be:
/// * `opaque` to use an opaque ID for the value instead of projecting the value itself
/// * `deref` to dereference the value before doing other projection steps
/// * `omit` to omit the field from the projection
/// * `self` to copy the field as if it implemented `Projectable` (only use if the type cannot
///   implement `Projectable` due to orphan rules)
#[proc_macro_derive(DefaultProjection, attributes(projection, oqueue_metadata))]
pub fn default_projection_derive(input: TokenStream) -> TokenStream {
    default_projection::derive(input)
}

/// Marks a type as trivially projectable.
///
/// A `Projectable` type projects to itself, so it gets the blanket `DefaultProjection` impl.
#[proc_macro_derive(Projectable)]
pub fn projectable_derive(input: TokenStream) -> TokenStream {
    default_projection::projectable_derive(input)
}

/// Records a type's structure for OQueue filesystem metadata.
#[proc_macro_derive(OQueueTypeMetadata)]
pub fn oqueue_type_metadata_derive(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as syn::DeriveInput);
    metadata::runtime_registration(&input, None).into()
}

/// Accepts projection derives in baseline mode without generating OQueue code.
#[proc_macro_derive(DefaultProjectionNoop, attributes(projection))]
pub fn default_projection_noop_derive(_input: TokenStream) -> TokenStream {
    TokenStream::new()
}

/// Accepts projectable derives in baseline mode without generating OQueue code.
#[proc_macro_derive(ProjectableNoop)]
pub fn projectable_noop_derive(_input: TokenStream) -> TokenStream {
    TokenStream::new()
}

/// A macro attribute to mark the kernel entry point.
///
/// # Bootstrap Context
///
/// After initializing itself on the BSP,
/// OSTD transfers control to this kernel entrypoint function marked with `#[ostd::main]`.
/// Symmetrically, each AP also has a kernel entrypoint function,
/// which is specified with `ostd::boot::smp::register_ap_entry`.
///
/// Both BSP and AP kernel entrypoints execute code in the **bootstrap context**,
/// which is intended to provide an opportunity for an OSTD-based kernel to
/// perform all sorts of necessary initialization steps
/// before spawning kernel/user tasks to execute code in the task context.
///
/// The bootstrap context has the following limitations:
/// 1. No current task: Unlike the task context, the bootstrap context is not
///    associated with a task. So calling `Task::current` in the bootstrap
///    context always gets a `None`.
/// 2. No turning back: The kernel code execution eventually transitions
///    from the bootstrap context to the task context. This transition is
///    triggered by doing `return` or by calling `Task::yield_now`
///    in a kernel entrypoint function.
///    Either way, there is no turning back once leaving the bootstrap context.
///
/// # Custom Task Scheduler
///
/// One key initialization step is to set up a custom task scheduler.
/// To do so, the bootstrap code should initialize the task scheduler and then
/// enable it by injecting it into OSTD (see `ostd::task::scheduler::inject_scheduler`).
/// If no scheduler is injected until a scheduler-related operation (e.g., `Task::yield_now`) is triggered,
/// then the default FIFO task scheduler will be used by OSTD.
///
/// # Examples
///
/// The high-level workflow of a typical entrypoint function is demonstrated below:
///
/// ```ignore
/// use ostd::boot::smp;
/// use ostd::task::{Task, TaskOptions};
///
/// #[ostd::main]
/// fn bsp_entrypoint() {
///     // Call `ostd::task::scheduler::inject_scheduler` here
///     // to specify a custom scheduler.
///
///     // Perform initialization steps on BSP here.
///
///     smp::register_ap_entry(ap_entrypoint);
///
///     TaskOptions::new(idle_task_fn).spawn();
///     // Returning from here transitions to the task context.
/// }
///
/// fn ap_entrypoint() {
///     // Perform initialization steps on AP here.
///
///     TaskOptions::new(idle_task_fn).spawn().unwrap();
///     // Returning from here transitions to the task context.
/// }
///
/// fn idle_task_fn() {
///     loop {
///         Task::yield_now();
///     }
/// }
/// ```
#[proc_macro_attribute]
pub fn main(_attr: TokenStream, item: TokenStream) -> TokenStream {
    let main_fn = parse_macro_input!(item as ItemFn);
    let main_fn_name = &main_fn.sig.ident;
    let body = ostd_main_body(main_fn_name);

    quote!(
        #[cfg(not(ktest))]
        // SAFETY: The name does not collide with other symbols.
        #[unsafe(no_mangle)]
        extern "Rust" fn __ostd_main() -> ! {
            #body
        }

        #[expect(unused)]
        #main_fn
    )
    .into()
}

/// A macro attribute to mark the unit test kernel entry point.
///
/// This macro is used for internal OSDK implementation. Do not use it
/// directly.
#[doc(hidden)]
#[proc_macro_attribute]
pub fn test_main(_attr: TokenStream, item: TokenStream) -> TokenStream {
    let main_fn = parse_macro_input!(item as ItemFn);
    let main_fn_name = &main_fn.sig.ident;
    let body = ostd_main_body(main_fn_name);

    quote!(
        // SAFETY: The name does not collide with other symbols.
        #[unsafe(no_mangle)]
        extern "Rust" fn __ostd_main() -> ! {
            #body
        }

        #main_fn
    )
    .into()
}

fn ostd_main_body(main_fn_name: &Ident) -> proc_macro2::TokenStream {
    quote! {
        let _: () = #main_fn_name();

        ::ostd::task::Task::yield_now();

        // If we reach this point, the user-provided main function did not
        // spawn any tasks, so there is nothing left to schedule.
        // Power off gracefully.
        ::core::assert!(::ostd::task::Task::current().is_none());
        ::ostd::power::poweroff(::ostd::power::ExitCode::Success);
    }
}

/// A macro attribute for the global frame allocator.
///
/// The attributed static variable will be used to provide frame allocation
/// for the kernel.
///
/// # Examples
///
/// ```ignore
/// use core::alloc::Layout;
/// use ostd::{mm::{frame::GlobalFrameAllocator, Paddr}, global_frame_allocator};
///
/// // Of course it won't work because all allocations will fail.
/// // It's just an example.
/// #[global_frame_allocator]
/// static ALLOCATOR: MyFrameAllocator = MyFrameAllocator;
///
/// struct MyFrameAllocator;
///
/// impl GlobalFrameAllocator for MyFrameAllocator {
///     fn alloc(&self, _layout: Layout) -> Option<Paddr> { None }
///     fn dealloc(&self, _paddr: Paddr, _size: usize) {}
/// }
/// ```
#[proc_macro_attribute]
pub fn global_frame_allocator(_attr: TokenStream, item: TokenStream) -> TokenStream {
    // Make a `static __GLOBAL_FRAME_ALLOCATOR_REF: &'static dyn GlobalFrameAllocator`
    // That points to the annotated static variable.

    let item = parse_macro_input!(item as syn::ItemStatic);
    let static_name = &item.ident;

    quote!(
        // SAFETY: The name does not collide with other symbols.
        #[unsafe(no_mangle)]
        static __GLOBAL_FRAME_ALLOCATOR_REF: &'static dyn ::ostd::mm::frame::GlobalFrameAllocator =
            &#static_name;

        #item
    )
    .into()
}

/// A macro attribute to register the global heap allocator.
///
/// The attributed static variable will be used to provide heap allocation
/// for the kernel.
///
/// This attribute is not to be confused with Rust's built-in
/// [`global_allocator`] attribute, which applies to a static variable
/// implementing the unsafe `GlobalAlloc` trait. In contrast, the
/// [`macro@global_heap_allocator`] attribute does not require the heap allocator to
/// implement an unsafe trait. [`macro@global_heap_allocator`] eventually relies on
/// [`global_allocator`] to customize Rust's heap allocator.
///
/// # Examples
///
/// ```ignore
/// use core::alloc::{AllocError, Layout};
/// use ostd::{mm::heap::{GlobalHeapAllocator, HeapSlot}, global_heap_allocator};
///
/// // Of course it won't work and all allocations will fail.
/// // It's just an example.
/// #[global_heap_allocator]
/// static ALLOCATOR: MyHeapAllocator = MyHeapAllocator;
///
/// struct MyHeapAllocator;
///
/// impl GlobalHeapAllocator for MyHeapAllocator {
///     fn alloc(&self, _layout: Layout) -> Result<HeapSlot, AllocError> { None }
///     fn dealloc(&self, _slot: HeapSlot) -> Result<(), AllocError> {}
/// }
/// ```
#[proc_macro_attribute]
pub fn global_heap_allocator(_attr: TokenStream, item: TokenStream) -> TokenStream {
    // Make a `static __GLOBAL_HEAP_ALLOCATOR_REF: &'static dyn GlobalHeapAllocator`
    // That points to the annotated static variable.

    let item = parse_macro_input!(item as syn::ItemStatic);
    let static_name = &item.ident;

    quote!(
        // SAFETY: The name does not collide with other symbols.
        #[unsafe(no_mangle)]
        static __GLOBAL_HEAP_ALLOCATOR_REF: &'static dyn ::ostd::mm::heap::GlobalHeapAllocator =
            &#static_name;

        #item
    )
    .into()
}

/// A macro attribute to map allocation layouts to slot sizes and types.
///
/// In OSTD, both slab slots and large slots are used to serve heap allocations.
/// Slab slots must come from slabs of fixed sizes, while large slots can be
/// allocated by frame allocation, with sizes being multiples of pages.
/// OSTD must know the user's decision on the size and type of a slot to serve
/// an allocation with a given layout.
///
/// This macro should be used to annotate a function that maps a layout to the
/// slot size and the type. The function should return `None` if the layout is
/// not supported.
///
/// The annotated function should be idempotent, meaning the result should be the
/// same for the same layout. OSDK enforces this by only allowing the function
/// to be `const`.
#[proc_macro_attribute]
pub fn global_heap_allocator_slot_map(_attr: TokenStream, item: TokenStream) -> TokenStream {
    // Rewrite the input `const fn __any_name__(layout: Layout) -> Option<SlotInfo> { ... }` to
    // `const extern "Rust" fn __global_heap_slot_info_from_layout(layout: Layout) -> Option<SlotInfo> { ... }`.

    let item = parse_macro_input!(item as ItemFn);
    let fn_name = &item.sig.ident;

    // Reject if the input is not a `const fn`.
    assert!(
        item.sig.constness.is_some(),
        "the annotated function must be `const`"
    );

    quote!(
        // SAFETY: The name does not collide with other symbols.
        #[unsafe(no_mangle)]
        const extern "Rust" fn __global_heap_slot_info_from_layout(
            layout: ::core::alloc::Layout,
        ) -> ::core::option::Option<::ostd::mm::heap::SlotInfo> {
            #fn_name(layout)
        }

        #item
    )
    .into()
}

/// A macro attribute to register a parser for early command line arguments.
///
/// The attributed function will be used to parse the early command line
/// arguments. The function takes a single parameter of type `&str` and
/// returns an `EarlyCmdline` struct.
///
/// Note that the function will be called during an early boot stage. It
/// must not cause soundness issues even if OSTD has not been fully initialized
/// (e.g., the heap may be unavailable). OSDK enforces this by only allowing
/// the function to be `const`.
#[proc_macro_attribute]
pub fn early_cmdline_parser(_attr: TokenStream, item: TokenStream) -> TokenStream {
    let item = parse_macro_input!(item as ItemFn);
    let fn_name = &item.sig.ident;

    // Reject if the input is not a `const fn`.
    assert!(
        item.sig.constness.is_some(),
        "the annotated function must be `const`"
    );

    quote!(
        // SAFETY: The name does not collide with other symbols.
        #[unsafe(no_mangle)]
        const extern "Rust" fn __early_cmdline_parser(
            cmdline: &str,
        ) -> ::ostd::boot::EarlyCmdline {
            #fn_name(cmdline)
        }

        #item
    )
    .into()
}

/// A macro attribute for the panic handler.
///
/// The attributed function will be used to override OSTD's default
/// implementation of Rust's `#[panic_handler]`. The function takes a single
/// parameter of type `&core::panic::PanicInfo` and does not return.
#[proc_macro_attribute]
pub fn panic_handler(_attr: TokenStream, item: TokenStream) -> TokenStream {
    let handler_fn = parse_macro_input!(item as ItemFn);
    let handler_fn_name = &handler_fn.sig.ident;

    quote!(
        #[cfg(not(ktest))]
        // SAFETY: The name does not collide with other symbols.
        #[unsafe(no_mangle)]
        extern "Rust" fn __ostd_panic_handler(info: &::core::panic::PanicInfo) -> ! {
            #handler_fn_name(info);
        }

        #[expect(unused)]
        #handler_fn
    )
    .into()
}

/// A macro attribute for the unit test panic handler.
///
/// This macro is used for internal OSDK implementation. Do not use it
/// directly.
#[doc(hidden)]
#[proc_macro_attribute]
pub fn test_panic_handler(_attr: TokenStream, item: TokenStream) -> TokenStream {
    let handler_fn = parse_macro_input!(item as ItemFn);
    let handler_fn_name = &handler_fn.sig.ident;

    quote!(
        // SAFETY: The name does not collide with other symbols.
        #[unsafe(no_mangle)]
        extern "Rust" fn __ostd_panic_handler(info: &::core::panic::PanicInfo) -> ! {
            #handler_fn_name(info);
        }

        #handler_fn
    )
    .into()
}

/// The test attribute macro to mark a test function.
///
/// # Examples
///
/// For crates other than `ostd`,
/// this macro can be used in the following form.
///
/// ```ignore
/// use ostd::prelude::*;
///
/// #[ktest]
/// fn fn() {
///     assert_eq!(1 + 1, 2);
/// }
/// ```
///
/// For `ostd` crate itself,
/// this macro can be used in the form
///
/// ```ignore
/// use crate::prelude::*;
///
/// #[ktest]
/// fn fn() {
///     assert_eq!(1 + 1, 2);
/// }
/// ```
#[proc_macro_attribute]
pub fn ktest(attr: TokenStream, item: TokenStream) -> TokenStream {
    // Assuming that the item has type `fn() -> ()`, otherwise panics.
    let input = parse_macro_input!(item as ItemFn);
    assert!(
        input.sig.inputs.is_empty(),
        "test functions should have no arguments"
    );
    assert!(
        matches!(input.sig.output, syn::ReturnType::Default),
        "test functions should return `()`"
    );

    // Generate a random identifier to avoid name conflicts.
    let fn_id: String = rand::rng()
        .sample_iter(&Alphanumeric)
        .take(8)
        .map(char::from)
        .collect();

    let fn_name = &input.sig.ident;
    let fn_ktest_item_name = Ident::new(
        &format!("{}_ktest_item_{}", input.sig.ident, fn_id),
        proc_macro2::Span::call_site(),
    );

    // Emit warnings similar to `clippy::redundant_test_prefix`.
    emit_redundant_test_prefix_warnings(attr, &input.sig.ident);

    // Deal with `#[should_panic]`.
    let panic_expectation_tokens = generate_panic_expectation_tokens(&input.attrs);

    let package_name = std::env::var("CARGO_PKG_NAME").unwrap();
    let span = proc_macro2::Span::call_site();
    let line = span.start().line;
    let col = span.start().column;

    let register_ktest_item = if package_name.as_str() == "ostd" {
        quote! {
            #[cfg(ktest)]
            #[used]
            // SAFETY: This is properly handled in the linker script.
            #[unsafe(link_section = ".ktest_array")]
            static #fn_ktest_item_name: ::ostd_test::KtestItem = ::ostd_test::KtestItem::new(
                #fn_name,
                #panic_expectation_tokens,
                ::ostd_test::KtestItemInfo {
                    module_path: ::core::module_path!(),
                    fn_name: ::core::stringify!(#fn_name),
                    package: #package_name,
                    source: ::core::file!(),
                    line: #line,
                    col: #col,
                },
            );
        }
    } else {
        quote! {
            #[cfg(ktest)]
            #[used]
            // SAFETY: This is properly handled in the linker script.
            #[unsafe(link_section = ".ktest_array")]
            static #fn_ktest_item_name: ::ostd::ktest::KtestItem = ::ostd::ktest::KtestItem::new(
                #fn_name,
                #panic_expectation_tokens,
                ::ostd::ktest::KtestItemInfo {
                    module_path: ::core::module_path!(),
                    fn_name: ::core::stringify!(#fn_name),
                    package: #package_name,
                    source: ::core::file!(),
                    line: #line,
                    col: #col,
                },
            );
        }
    };

    let output = quote! {
        #input

        #register_ktest_item
    };

    TokenStream::from(output)
}

fn emit_redundant_test_prefix_warnings(attr: TokenStream, ident: &Ident) {
    let should_have_test_prefix = if !attr.is_empty() {
        // This is an equivalent of `#[expect(clippy::redundant_test_prefix)]`.
        assert_eq!(
            attr.to_string(),
            "expect_redundant_test_prefix",
            "unknown arguments"
        );
        true
    } else {
        false
    };

    fn should_deny_warnings(rustflags: &str) -> bool {
        let options = rustflags.split_whitespace().collect::<Vec<_>>();

        if options.is_empty() {
            return false;
        }

        if options.contains(&"-Dwarnings") {
            return true;
        }

        for i in 0..options.len() - 1 {
            if (options[i] == "--deny" || options[i] == "-D") && options[i + 1] == "warnings" {
                return true;
            }
        }

        false
    }

    // FIXME: `-Dwarnings` cannot automatically convert warnings generated from procedural macros
    // into errors. So we do this manually. Remove this workaround when the upstream changes
    // resolve the issue (see <https://github.com/rust-lang/rust/pull/135432>).
    let lint_level = if let Ok(rustflags) = std::env::var("RUSTFLAGS")
        && should_deny_warnings(rustflags.as_str())
    {
        Level::Error
    } else {
        Level::Warning
    };

    let test_prefix_stripped = ident
        .to_string()
        .strip_prefix("test_")
        .map(ToOwned::to_owned);

    if !should_have_test_prefix && let Some(name_to_suggest) = test_prefix_stripped {
        Diagnostic::spanned(
            ident.span().unwrap(),
            lint_level,
            "redundant `test_` prefix in test function name",
        )
        .span_help(
            ident.span().unwrap(),
            format!(
                "consider removing the `test_` prefix: `{}`",
                name_to_suggest
            ),
        )
        .span_help(
            Span::call_site(),
            "consider allowing the lint: `#[ktest(expect_redundant_test_prefix)]`",
        )
        .help(
            "for further information visit \
             https://rust-lang.github.io/rust-clippy/master/index.html#redundant_test_prefix",
        )
        .emit()
    } else if should_have_test_prefix && test_prefix_stripped.is_none() {
        Diagnostic::spanned(
            ident.span().unwrap(),
            lint_level,
            "no redundant `test_` prefix in test function name",
        )
        .span_help(
            Span::call_site(),
            "consider removing the expectation: `#[ktest]`",
        )
        .emit();
    };
}

fn generate_panic_expectation_tokens(attrs: &[syn::Attribute]) -> proc_macro2::TokenStream {
    fn is_should_panic_attr(attr: &syn::Attribute) -> bool {
        attr.path()
            .segments
            .iter()
            .any(|segment| segment.ident == "should_panic")
    }

    let mut attr_iter = attrs.iter();
    let Some(should_panic_attr) = attr_iter.find(|&attr| is_should_panic_attr(attr)) else {
        let tokens = quote! { (false, None) };
        return tokens;
    };
    assert!(
        !attr_iter.any(is_should_panic_attr),
        "multiple `should_panic` attributes"
    );

    match &should_panic_attr.meta {
        syn::Meta::List(list) => {
            if let Ok(expected_assign) = syn::parse2::<syn::ExprAssign>(list.tokens.clone())
                && let Expr::Lit(lit) = *expected_assign.right
                && let syn::Lit::Str(expectation) = lit.lit
            {
                let tokens = quote! { (true, Some(#expectation)) };
                return tokens;
            }
        }
        syn::Meta::Path(_) => {
            let tokens = quote! { (true, None) };
            return tokens;
        }
        _ => (),
    }

    panic!(
        "`should_panic` attributes should only have zero or one `expected` argument, \
         with the format of `expected = \"<panic message>\"`"
    );
}

/// Implement `OstdError` for an error type. This adds fields to the variant to carry the context
/// (which is why it cannot be a derive macro).
///
/// This uses attributes on variants in the form: `#[ostd_error(context([kind]))`, where `kind` is
/// one of a `boxed`, `inline`, `source`, or `none`.
///
/// * Boxed: the context is stored in a box in the error. This is the default, but require memory
///   allocation.
/// * Inline: the context is stored directly in the error. This increases the size of the error (by
///   almost 100 bytes if stack capture is on), but does not require allocation.
/// * Source: get the context from the source. The variant must have a `source` field which
///   implements `OstdError`.
/// * None: do not store or provide any context.
///
/// In general, boxed or source should be used. If the error needs to be produced when allocation is
/// not allowed, use inline. If the memory overhead is too high, use `none`. The last case means the
/// error will not have good debugging information and if possible, the error should be wrapped in
/// another error which *does* have context as soon as possible.
#[proc_macro_attribute]
pub fn ostd_error(_args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as Item);
    ostd_error_impl::ostd_error_impl(input)
}

// TODO: The select syntax (and name) should be revisited. This provides a good starting point, but it also has some
// issues, such as rust-analyzer refactors not working and not having a clean way to match over different message forms.

/// Wait for one of multiple conditions to become true and execute the appropriate block.
///
/// The syntax is a series of if-let statements (separated by commas for technical reasons) where the RHS of each
/// binding is in the form `[blocker].fields_and_methods`. `select` will block waiting for any of the blockers and then
/// run all the if statements. The pattern must be irrefutable.
///
/// For example:
///
/// ```ignore
/// ostd_macros::select!(
///     if let msg = receiver1.try_produce() {
///         assert_eq!(msg.x, receiver1_counter);
///         receiver1_counter += 1;
///     },
///     if let TestMessage { x } = receiver2.try_produce() {
///         assert_eq!(x, receiver2_counter);
///         receiver2_counter += 1;
///     }
/// )
/// ```
///
/// NOTE: Keep the code inside the macro short and call into separate functions if possible. Inside macros IDE
/// assistance does not always work correctly and those tools are worth having for as much code as possible.
#[proc_macro]
pub fn select(input: TokenStream) -> TokenStream {
    let input = syn::parse_macro_input!(input as select::SelectInput);
    let output = select::select_macro_impl(input);
    output.into()
}

/// Creates call and return OQueues for marked methods in a trait or impl.
///
/// ```ignore
/// #[trace_methods(visibility = pub(crate))]
/// trait Socket {
///     #[trace]
///     fn connect(&self, address: SocketAddr) -> Result<()>;
/// }
///
/// #[trace_methods(trait_module = crate::net)]
/// impl Socket for TcpSocket {
///     #[trace]
///     fn connect(&self, #[trace(only = call)] address: SocketAddr) -> Result<()> { /* ... */ }
/// }
/// ```
///
/// OQueues are named using: the crate, the module path, the type or trait name, the method, and
/// finally either `call` or `return`. For example, if the above declarations are in `net::socket`
/// in the `aster_core` crate (`kernel/core`), then the `connect` call OQueue will be
/// `aster_core.net.socket.Socket.connect.call`. For trait methods, the OQueues are named after the
/// *trait*, not the type implementing it (so all `impl`s share the same OQueues). For inherent
/// methods, their OQueues are named after the type.
///
/// The event types are in a `snake_case` module named after the trait or implementing type. They
/// are named in `CamelCase` based on the method name followed by `Call` or `Return`. For example,
/// the type are `net::socket::socket::ConnectCall` and `net::socket::socket::ConnectReturn` for
/// `connect`.
///
/// Fields are named based on argument names (from the `trait` declaration or the `impl` for
/// inherent methods). The names are the argument names without leading underscores (to make names
/// independent of if an argument is used), and `return_value` for the return value. Any field names
/// which conflict with Rust keywords have `_` appended (e.g., `self_`). For methods declared in a
/// trait, `self` has type `&dyn Trait`. For inherent methods, `self` has type `&Type`
///
/// Use `trait_module = ...` on a trait `impl` to give the path to the module containing the trait
/// when the trait path is unqualified.
///
/// Use `visibility = ...` to specify the visibility of the event types.
///
/// Arguments may be left out of either event with `#[trace(only = call)]` or
/// `#[trace(only = return)]`. An empty `#[trace(only = ())]` omits an argument from both events.
/// Arguments and the return value can be given `#[projection(...)]` attributes which are passed
/// though to the underlying derived `DefaultProjection`. The macro automatically adds `deref` along
/// with other projection options, because the the generated event structure contains *reference* to
/// the argument type. The `self` argument is automatically projected as an opaque ID.
#[proc_macro_attribute]
pub fn trace_methods(attr: TokenStream, input: TokenStream) -> TokenStream {
    let options = syn::parse_macro_input!(attr as ImplOptions);
    let item = syn::parse_macro_input!(input as Item);
    let result = match item {
        Item::Impl(impl_block) => trace_methods::trace_methods_impl(options, impl_block),
        Item::Trait(trait_item) => trace_methods::trace_methods_trait(options, trait_item),
        item => Err(syn::Error::new_spanned(
            item,
            "trace_methods must be placed on a trait or impl",
        )),
    };
    result.unwrap_or_else(syn::Error::into_compile_error).into()
}

/// Keeps traced methods unchanged in baseline mode, removing their tracing annotations.
#[proc_macro_attribute]
pub fn baseline_trace_methods(attr: TokenStream, input: TokenStream) -> TokenStream {
    let _options = syn::parse_macro_input!(attr as ImplOptions);
    let item = syn::parse_macro_input!(input as Item);
    trace_methods::baseline_trace_methods(item)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Implement `serde::Serialize` for a struct by serializing it as a tuple, instead of a map with
/// field names. This reduces the encoding overhead at the cost of the data no longer being fully
/// self describing. It has type information, but not field names.
///
/// All fields must implement `Serialize`, and serialization uses that impl. So, the serialized
/// value will not be a flat tuple, but instead of tuple of the other serializations which may be of
/// any type (tuple, record, etc).
///
/// # Example
///
/// ```ignore
/// #[derive(TupleSerialize)]
/// struct SimpleStruct {
///     field1: u64,
///     field2: u32,
/// }
/// ```
///
/// This will generate:
/// ```ignore
/// impl serde::Serialize for SimpleStruct {
///     fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
///         let mut tup = serializer.serialize_tuple(2)?;
///         tup.serialize_element(&self.field1)?;
///         tup.serialize_element(&self.field2)?;
///         tup.end()
///     }
/// }
/// ```
#[proc_macro_derive(TupleSerialize)]
pub fn tuple_serialize_derive(input: TokenStream) -> TokenStream {
    tuple_serialize::tuple_serialize_derive(input)
}

/// Accepts `Element` derives in baseline mode without generating OQueue code.
#[proc_macro_derive(ElementNoop)]
pub fn element_noop_derive(_input: TokenStream) -> TokenStream {
    TokenStream::new()
}

/// Derive macro for the `Element` trait.
///
/// This macro generates an `ElementDescriptor` for types with lifetime parameters,
/// or uses `LifetimelessElementDescriptor` for types without lifetime parameters.
#[proc_macro_derive(Element, attributes(oqueue_metadata))]
pub fn element_derive(input: TokenStream) -> TokenStream {
    element::element_derive(input)
}

/// Emit a structured value to a named OQueue, optionally setting `length` and `docs`.
#[proc_macro]
pub fn trace_structured_data(input: TokenStream) -> TokenStream {
    trace_structured_data::expand(input)
}

/// Record a projectable type alias and its documentation for OQueue metadata.
#[proc_macro_attribute]
pub fn projectable(_attr: TokenStream, input: TokenStream) -> TokenStream {
    let alias = parse_macro_input!(input as syn::ItemType);
    let name = alias.ident.to_string();
    let ty = &alias.ty;
    let visibility = &alias.vis;
    if let Err(error) = metadata::write("type", &name, || {
        Ok(serde_json::json!({
            "docs": metadata::docs(&alias.attrs),
            "visibility": metadata::format_visibility(visibility),
            "alias": metadata::format_type(ty),
        }))
    }) {
        return error.into_compile_error().into();
    }
    let runtime = metadata::runtime_alias(&alias);
    quote!(#alias #runtime).into()
}
