package ru.sheriffanya.mcsa;

import android.os.ParcelFileDescriptor;
import android.system.ErrnoException;

import java.io.FileDescriptor;
import java.io.IOException;
import java.nio.charset.StandardCharsets;

final class NativeFileOps {
    private NativeFileOps() {}

    private static class Library {
        static { System.loadLibrary("mcsa_files"); }
        static void ensureLoaded() {}
    }

    private static native int renameNoReplace(int dir, byte[] from, byte[] to);

    static void publish(FileDescriptor parent, String from, String to) throws IOException, ErrnoException {
        try (ParcelFileDescriptor dir = ParcelFileDescriptor.dup(parent)) {
            Library.ensureLoaded();
            int error = renameNoReplace(dir.getFd(), from.getBytes(StandardCharsets.UTF_8),
                    to.getBytes(StandardCharsets.UTF_8));
            if (error != 0) throw new ErrnoException("renameat2", error);
        } catch (LinkageError e) {
            throw new IOException("Недоступна безопасная публикация файла.", e);
        }
    }
}
