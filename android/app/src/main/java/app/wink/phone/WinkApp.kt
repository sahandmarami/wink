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
    }

    // pictures and the first frame of videos in the chat
    override fun newImageLoader(): ImageLoader = ImageLoader.Builder(this)
        .components { add(VideoFrameDecoder.Factory()) }
        .crossfade(true)
        .build()
}
