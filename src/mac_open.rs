//! Route Finder opens and the macOS Quit menu through the editor.
use objc2::{
    MainThreadMarker, MainThreadOnly, class, define_class, ffi, msg_send,
    rc::Retained,
    runtime::{AnyObject, Imp, Sel},
    sel,
};
use objc2_foundation::{NSArray, NSNotification, NSNotificationCenter, NSObject, NSURL, ns_string};
use std::{
    ffi::{CStr, OsStr},
    os::unix::ffi::OsStrExt,
    path::PathBuf,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

/// Whether the editor holds unsaved changes, so a quit from outside (logout, a script) can ask.
static UNSAVED: AtomicBool = AtomicBool::new(false);

/// NSApplicationTerminateReply values.
const TERMINATE_CANCEL: usize = 0;
const TERMINATE_NOW: usize = 1;

type ShouldTerminate = unsafe extern "C-unwind" fn(&AnyObject, Sel, &AnyObject) -> usize;

type QuitAction = unsafe extern "C-unwind" fn(&AnyObject, Sel, &AnyObject);

type OpenDocuments = unsafe extern "C-unwind" fn(&AnyObject, Sel, &AnyObject, &NSArray<NSURL>);

static PATH: Mutex<Option<PathBuf>> = Mutex::new(None);
/// Project files in the same Finder open beyond the first; the editor holds one project.
static SKIPPED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static CONTEXT: OnceLock<egui::Context> = OnceLock::new();

define_class!(
    // NSObject permits subclassing, and AppKit sends this notification on the main thread.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    pub(crate) struct DocumentObserver;

    impl DocumentObserver {
        #[unsafe(method(installDocumentOpen:))]
        fn install_document_open(&self, _notification: &NSNotification) {
            // SAFETY: Winit has installed its delegate before this notification, and both messages
            // are AppKit's own with these return types. Our selectors are added without
            // replacing its lifecycle methods.
            let delegate: Option<Retained<AnyObject>> = unsafe {
                let app: Retained<NSObject> = msg_send![class!(NSApplication), sharedApplication];
                msg_send![&*app, delegate]
            };
            if let Some(delegate) = delegate {
                let method = sel!(application:openURLs:);
                if delegate.class().instance_method(method).is_none() {
                    // SAFETY: AppKit's NSApplicationDelegate selector takes two object parameters
                    // and returns void. Objective-C stores method pointers as an erased IMP.
                    unsafe {
                        let callback: OpenDocuments = open_documents;
                        ffi::class_addMethod(
                            std::ptr::from_ref(delegate.class()).cast_mut(),
                            method,
                            std::mem::transmute::<OpenDocuments, Imp>(callback),
                            c"v@:@@".as_ptr(),
                        );
                    }
                }
                let should_terminate = sel!(applicationShouldTerminate:);
                if delegate.class().instance_method(should_terminate).is_none() {
                    // SAFETY: takes the NSApplication and returns an NSApplicationTerminateReply,
                    // matching `ShouldTerminate` and the "Q@:@" type encoding.
                    unsafe {
                        let callback: ShouldTerminate = should_terminate_app;
                        ffi::class_addMethod(
                            std::ptr::from_ref(delegate.class()).cast_mut(),
                            should_terminate,
                            std::mem::transmute::<ShouldTerminate, Imp>(callback),
                            c"Q@:@".as_ptr(),
                        );
                    }
                }
                let quit = sel!(openMapVideoQuit:);
                if delegate.class().instance_method(quit).is_none() {
                    // SAFETY: the menu action takes the sender object and returns void, matching
                    // `QuitAction` and the "v@:@" type encoding.
                    unsafe {
                        let callback: QuitAction = request_quit;
                        ffi::class_addMethod(
                            std::ptr::from_ref(delegate.class()).cast_mut(),
                            quit,
                            std::mem::transmute::<QuitAction, Imp>(callback),
                            c"v@:@".as_ptr(),
                        );
                    }
                }
            }
        }
    }
);

unsafe extern "C-unwind" fn open_documents(
    _delegate: &AnyObject,
    _method: Sel,
    _application: &AnyObject,
    urls: &NSArray<NSURL>,
) {
    let mut found = 0;
    for index in 0..urls.count() {
        let url = urls.objectAtIndex(index);
        if !url.isFileURL() {
            continue;
        }
        // SAFETY: NSURL owns the filesystem representation for the life of this conversion.
        let bytes = unsafe { CStr::from_ptr(url.fileSystemRepresentation().as_ptr()) };
        let path = PathBuf::from(OsStr::from_bytes(bytes.to_bytes()));
        if path
            .extension()
            .and_then(OsStr::to_str)
            .is_some_and(|ext| ext.eq_ignore_ascii_case("omv") || ext.eq_ignore_ascii_case("json"))
        {
            found += 1;
            if found == 1 {
                *PATH.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(path);
            }
        }
    }
    if found > 0 {
        SKIPPED.store(found - 1, std::sync::atomic::Ordering::Relaxed);
        if let Some(context) = CONTEXT.get() {
            context.request_repaint();
        }
    }
}

unsafe extern "C-unwind" fn request_quit(_delegate: &AnyObject, _method: Sel, _sender: &AnyObject) {
    if let Some(context) = CONTEXT.get() {
        context.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
    }
}

/// A quit from outside the menu (logout, restart, a script). With unsaved changes it goes through
/// the window's close, which asks Save / Don't Save / Cancel; the window close then ends the app.
unsafe extern "C-unwind" fn should_terminate_app(
    _delegate: &AnyObject,
    _method: Sel,
    _application: &AnyObject,
) -> usize {
    match CONTEXT.get() {
        Some(context) if UNSAVED.load(Ordering::Relaxed) => {
            context.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
            context.request_repaint();
            TERMINATE_CANCEL
        }
        _ => TERMINATE_NOW,
    }
}

pub(crate) fn set_unsaved(unsaved: bool) {
    UNSAVED.store(unsaved, Ordering::Relaxed);
}

pub(crate) fn install() -> Retained<DocumentObserver> {
    let main = MainThreadMarker::new().expect("document observer requires the main thread");
    let this = DocumentObserver::alloc(main).set_ivars(());
    // SAFETY: NSObject accepts init on the allocated subclass.
    let observer: Retained<DocumentObserver> = unsafe { msg_send![super(this), init] };
    // SAFETY: the selector matches NSNotificationCenter's observer signature. Main
    // keeps the observer alive throughout the event loop.
    unsafe {
        NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
            &observer,
            sel!(installDocumentOpen:),
            Some(ns_string!("NSApplicationWillFinishLaunchingNotification")),
            None,
        );
    }
    observer
}

pub(crate) fn set_context(context: &egui::Context) {
    let _ = CONTEXT.set(context.clone());
    // Winit creates the application menu before constructing the editor. Route
    // its Quit item through the same close event as the native window button.
    // SAFETY: plain AppKit getters on the main thread, typed as AppKit declares them; the
    // target action is checked to exist on the delegate before it is set.
    unsafe {
        let app: Retained<NSObject> = msg_send![class!(NSApplication), sharedApplication];
        let delegate: Option<Retained<AnyObject>> = msg_send![&*app, delegate];
        let menu: Option<Retained<AnyObject>> = msg_send![&*app, mainMenu];
        let (Some(delegate), Some(menu)) = (delegate, menu) else {
            return;
        };
        let action = sel!(openMapVideoQuit:);
        if delegate.class().instance_method(action).is_none() {
            return;
        }
        let main_items: Retained<NSArray<AnyObject>> = msg_send![&*menu, itemArray];
        let Some(item) = main_items.firstObject() else {
            return;
        };
        let submenu: Option<Retained<AnyObject>> = msg_send![&*item, submenu];
        let Some(submenu) = submenu else { return };
        let items: Retained<NSArray<AnyObject>> = msg_send![&*submenu, itemArray];
        for index in 0..items.count() {
            let item = items.objectAtIndex(index);
            let previous: Option<Sel> = msg_send![&*item, action];
            if previous == Some(sel!(terminate:)) {
                let _: () = msg_send![&*item, setTarget: &*delegate];
                let _: () = msg_send![&*item, setAction: action];
                break;
            }
        }
    }
}

/// The project file Finder asked to open, and how many more in the same request were left out.
pub(crate) fn take_path() -> Option<(PathBuf, usize)> {
    let path = PATH.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()?;
    Some((path, SKIPPED.swap(0, std::sync::atomic::Ordering::Relaxed)))
}
