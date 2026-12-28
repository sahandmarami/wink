# zxing-android-embedded and OkHttp ship their own consumer rules; org.json is part of Android.
-dontwarn org.conscrypt.**
-dontwarn org.bouncycastle.**
-dontwarn org.openjsse.**
-keep class com.journeyapps.barcodescanner.** { *; }
