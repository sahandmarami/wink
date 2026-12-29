package app.wink.phone

import android.app.Application
import coil.ImageLoader
import coil.ImageLoaderFactory
import coil.decode.VideoFrameDecoder

class WinkApp : Application(), ImageLoaderFactory {
    override fun onCreate() {
        super.onCreate()
        Notifier.channels(this)
        Engine.init(this)
        // background checks are unique periodic work (KEEP): enqueueing on every start is cheap and makes
        // sure they exist even if the activity was never opened since an update
        try { CheckWorker.schedule(this) } catch (_: Exception) {}
    }

    // pictures and the first frame of videos in the chat
    override fun newImageLoader(): ImageLoader = ImageLoader.Builder(this)
        .components { add(VideoFrameDecoder.Factory()) }
        .crossfade(true)
        .build()
}
