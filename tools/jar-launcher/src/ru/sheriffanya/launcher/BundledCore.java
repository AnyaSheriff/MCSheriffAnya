package ru.sheriffanya.launcher;

import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.DigestInputStream;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.HexFormat;

import static java.nio.file.LinkOption.NOFOLLOW_LINKS;
import static ru.sheriffanya.launcher.Launcher.failure;

/** Необязательная автономная сборка для панели без доступа к GitHub. */
final class BundledCore {
    private static final String RESOURCE = "/mcsa/linux-x64";

    private BundledCore() {}

    static boolean install(Path cwd, Path binary) throws IOException {
        String digest;
        try (InputStream sha = BundledCore.class.getResourceAsStream(RESOURCE + ".sha256")) {
            if (sha == null) return false;
            digest = new String(sha.readNBytes(66), StandardCharsets.US_ASCII).strip();
            if (!digest.matches("[a-f0-9]{64}")) throw failure("Неверная контрольная сумма встроенного ядра.");
        }
        String arch = System.getProperty("os.arch", "");
        if (!"Linux".equals(System.getProperty("os.name")) || !(arch.equals("amd64") || arch.equals("x86_64"))) {
            throw failure("Эта автономная сборка предназначена для Linux x86_64.");
        }
        if (Files.exists(binary, NOFOLLOW_LINKS)) {
            if (Files.isRegularFile(binary, NOFOLLOW_LINKS)) {
                try (InputStream old = Files.newInputStream(binary, NOFOLLOW_LINKS)) {
                    if (matches(old, OutputStream.nullOutputStream(), digest)) return true;
                }
            }
            throw failure("Рядом с JAR уже есть другой mcsheriffanya. Сохраните его под другим именем и повторите запуск.");
        }
        Path tmp = Files.createTempFile(cwd, ".mcsa-core-", ".tmp");
        try {
            try (InputStream input = BundledCore.class.getResourceAsStream(RESOURCE);
                    OutputStream output = Files.newOutputStream(tmp, NOFOLLOW_LINKS)) {
                if (input == null || !matches(input, output, digest)) {
                    throw failure("Встроенное ядро повреждено. Загрузите server.jar заново.");
                }
            }
            // Публикуем только готовый файл. Даже при одновременном запуске не заменяем чужой бинарник.
            Files.createLink(binary, tmp);
        } finally {
            Files.deleteIfExists(tmp);
        }
        System.out.println("Установлено встроенное ядро. Автономная сборка обновляется вместе с server.jar.");
        return true;
    }

    private static boolean matches(InputStream input, OutputStream output, String expected) throws IOException {
        try {
            MessageDigest digest = MessageDigest.getInstance("SHA-256");
            long count = Launcher.copyLimited(new DigestInputStream(input, digest), output, Launcher.BINARY_LIMIT);
            return count > 0 && HexFormat.of().formatHex(digest.digest()).equals(expected);
        } catch (NoSuchAlgorithmException e) {
            throw failure("Не удалось проверить SHA-256 ядра.");
        }
    }
}
