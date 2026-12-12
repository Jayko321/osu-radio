#[cxx::bridge]
pub mod ffi {
    unsafe extern "C++" {
        include!("src/runtime.h");
        type QQmlApplicationEngine = cxx_qt_lib::QQmlApplicationEngine;
        #[rust_name = "configure_smoke_engine"]
        fn configureSmokeEngine(engine: Pin<&mut QQmlApplicationEngine>);
        #[rust_name = "configure_probe"]
        fn configureProbe(engine: Pin<&mut QQmlApplicationEngine>);
    }
}
