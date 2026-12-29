package app.wink.phone

import android.content.Context
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import java.util.concurrent.TimeUnit

/**
 * Background delivery without a permanent notification: every ~15 minutes (Android's minimum for
 * periodic work) Wink looks once for what the PC sent — over the Wi-Fi if the PC is there, through
 * Bale otherwise — and shows a notification for each new message. Opening the app checks at once.
 * It also looks for an app update about once a day.
 */
class CheckWorker(ctx: Context, params: WorkerParameters) : CoroutineWorker(ctx, params) {
    override suspend fun doWork(): Result {
        if (Engine.prefs.pairing != null) {
            try { Engine.checkOnce() } catch (_: Exception) {}
        }
        if (Engine.prefs.autoUpdate && System.currentTimeMillis() - Engine.prefs.lastUpdateCheck > 20 * 3600_000L) {
            try { Updater.check(applicationContext, quiet = true) } catch (_: Exception) {}
        }
        return Result.success()
    }

    companion object {
        private const val PERIODIC = "wink-check"
        private const val NOW = "wink-check-now"

        fun schedule(ctx: Context) {
            val c = Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build()
            val req = PeriodicWorkRequestBuilder<CheckWorker>(15, TimeUnit.MINUTES).setConstraints(c).build()
            WorkManager.getInstance(ctx).enqueueUniquePeriodicWork(PERIODIC, ExistingPeriodicWorkPolicy.KEEP, req)
        }

        /** One check as soon as the network allows. */
        fun now(ctx: Context) {
            val c = Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build()
            val req = OneTimeWorkRequestBuilder<CheckWorker>().setConstraints(c).build()
            WorkManager.getInstance(ctx).enqueueUniqueWork(NOW, ExistingWorkPolicy.REPLACE, req)
        }
    }
}
