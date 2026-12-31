# Called from Rust by name.
-keep class com.holycrop.mobile.Engine { native <methods>; }
-keep interface com.holycrop.mobile.Engine$Progress { *; }
-keep class * implements com.holycrop.mobile.Engine$Progress { *; }
