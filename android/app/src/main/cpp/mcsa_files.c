#define _GNU_SOURCE
#include <jni.h>
#include <errno.h>
#include <limits.h>
#include <linux/fs.h>
#include <string.h>
#include <sys/syscall.h>
#include <unistd.h>

static int leaf(JNIEnv *env, jbyteArray bytes, char *out) {
    if (!bytes) return EINVAL;
    jsize n = (*env)->GetArrayLength(env, bytes);
    if (n == 0) return EINVAL;
    if (n > NAME_MAX) return ENAMETOOLONG;
    (*env)->GetByteArrayRegion(env, bytes, 0, n, (jbyte *)out);
    if ((*env)->ExceptionCheck(env)) return EINVAL;
    out[n] = '\0';
    if (memchr(out, '\0', n) || strchr(out, '/') || strchr(out, '\\') ||
        !strcmp(out, ".") || !strcmp(out, "..")) return EINVAL;
    return 0;
}

JNIEXPORT jint JNICALL Java_ru_sheriffanya_mcsa_NativeFileOps_renameNoReplace(
        JNIEnv *env, jclass type, jint dir, jbyteArray from, jbyteArray to) {
    (void)type;
    if (dir < 0) return EBADF;
    char source[NAME_MAX + 1], target[NAME_MAX + 1];
    int error = leaf(env, from, source);
    if (error) return error;
    error = leaf(env, to, target);
    if (error) return error;
#if defined(__NR_renameat2) && defined(RENAME_NOREPLACE)
    if (syscall(__NR_renameat2, dir, source, dir, target, RENAME_NOREPLACE) == 0)
        return 0;
    return errno;
#else
    return ENOSYS;
#endif
}
