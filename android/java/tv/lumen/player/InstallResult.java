package tv.lumen.player;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageInstaller;

import java.io.File;
import java.io.FileWriter;

/** PackageInstaller reports the update here. A confirm screen is opened for the user. */
public class InstallResult extends BroadcastReceiver {
    @Override
    public void onReceive(Context context, Intent intent) {
        int status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE);
        if (status == PackageInstaller.STATUS_PENDING_USER_ACTION) {
            // The untyped getter throws on Android 13+ when the app targets that release.
            Intent confirm = android.os.Build.VERSION.SDK_INT >= 33
                    ? intent.getParcelableExtra(Intent.EXTRA_INTENT, Intent.class)
                    : intent.getParcelableExtra(Intent.EXTRA_INTENT);
            if (confirm != null) {
                confirm.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                try {
                    context.startActivity(confirm);
                } catch (RuntimeException ignored) {
                    write(context, "1\nCould not open the install confirmation.");
                    return;
                }
            }
            write(context, "pending\n");
            return;
        }
        String message = intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE);
        if (message == null) {
            message = "";
        }
        write(context, status + "\n" + message.replace('\n', ' '));
    }

    private static void write(Context context, String body) {
        try {
            File dir = context.getFilesDir();
            File tmp = new File(dir, "install-status.txt.tmp");
            File dest = new File(dir, "install-status.txt");
            FileWriter out = new FileWriter(tmp);
            out.write(body);
            out.close();
            //noinspection ResultOfMethodCallIgnored
            tmp.renameTo(dest);
        } catch (Exception ignored) {
        }
    }
}
