package probe;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;

// Один и тот же класс вызывают обычная Java при сборке и переводчик через команду.
// Данные и формат ответов не зависят от часов, локали и порядка обхода хеш-таблицы.
public final class ValueCases {
    private long ticks;
    private static long last;

    private static String integers(int x, int n) {
        int d = n == 0 ? -1 : n;
        int narrow = (byte)x + (short)x + (char)x;
        return narrow + "/" + (x / d) + "/" + (x % d) + "/" + (x >>> (n - 1))
            + "/" + Integer.toUnsignedString(x, 2 + n) + "/" + Integer.parseInt("１２３４");
    }

    private static String wide(int x, int n) {
        long b = n == 0 ? -1L : (long)n - 32L;
        long a = n == 0 ? Long.MIN_VALUE : ((long)x << 32) | (x & 0xffffffffL);
        if (n == 1) a = b;
        if (n == 2) a = Long.MAX_VALUE;
        int shift = n * 5 - 1;
        long result = (a + b) * (a - b) ^ (a >> shift) ^ (a >>> shift) ^ (b << shift);
        return (a < b) + "/" + (a == b) + "/" + (-a) + "/" + (a / b) + "/" + (a % b)
            + "/" + Long.toHexString(result) + "/" + Long.toUnsignedString(a, 2 + n);
    }

    private static String counters(int x) {
        ValueCases box = new ValueCases();
        box.ticks = x;
        last = box.ticks;
        long a = box.ticks++;
        long b = ++box.ticks;
        long c = ++last;
        return a + "/" + b + "/" + c + "/" + box.ticks + "/" + last;
    }

    private static String text(int n) {
        String s = "а🚀в🚀аб";
        int pos = n % s.length();
        return s.length() + "/" + (int)s.charAt(pos) + "/" + s.codePointAt(pos)
            + "/" + s.indexOf("🚀", n - 2) + "/" + s.lastIndexOf("🚀", n - 2)
            + "/" + s.indexOf(0xde80, n - 2) + "/" + s.startsWith("", n - 2)
            + "/" + s.substring(1, 4).hashCode() + "/" + s.compareTo("а🙂");
    }

    private static String buffers(int n) {
        StringBuilder part = new StringBuilder(n % 2 == 0 ? "б" : "ба");
        StringBuilder suffix = new StringBuilder(16).append("x").append(n);
        String s = "абаба";
        String before = String.valueOf(part);
        String changed = s.replace(part, suffix);
        part.append("!");
        CharSequence piece = new StringBuilder((CharSequence)part);
        StringBuilder out = new StringBuilder().append(piece).append((CharSequence)null, 1, 3);
        out.append(out, 0, 1);
        CharSequence sub = out.subSequence(1, out.length());
        return before + "/" + changed + "/" + s.contains(suffix) + "/" + s.contains(part)
            + "/" + s.contains(new StringBuilder("ба")) + "/" + before.equals(new StringBuilder(before))
            + "/" + new StringBuilder().append((Object)part).append((Object)null)
            + "/" + out + "/" + out.substring(0, 2) + "/" + (int)out.charAt(0)
            + "/" + sub.toString() + "/" + (int)piece.charAt(piece.length() - 1)
            + "/" + piece.subSequence(0, 1) + "/" + s.subSequence(1, 3);
    }

    private static String collections(int x) {
        List<Object> items = new ArrayList<>();
        items.add("A");
        items.add(null);
        items.add(x);
        Map<String, Object> map = new HashMap<>();
        map.put("line", items);
        Set<Integer> set = new HashSet<>();
        set.add(x);
        String snapshot = String.valueOf(map);
        items.set(0, true);
        return snapshot + "/" + map + "/" + set + "/" + new StringBuilder().append((Object)items);
    }

    private static String directCycles(int n) {
        List<Object> items = new ArrayList<>();
        items.add(n);
        items.add(items);
        Map<String, Object> map = new HashMap<>();
        map.put("loop", map);
        return String.valueOf(items) + "/" + String.valueOf(map);
    }

    private static String boxed(int x, int n) {
        Long key = Long.valueOf(x);
        Map<Long, Integer> counts = new HashMap<>();
        counts.put(key, x);
        Integer previous = counts.putIfAbsent(Long.valueOf(x), n);
        boolean replaced = counts.replace(key, x, n);
        return previous + "/" + replaced + "/" + counts.get(key) + "/" + key.hashCode()
            + "/" + Boolean.valueOf((x & 1) == 1).hashCode() + "/" + counts.remove(key, n);
    }

    public static String eval(int i) {
        int n = i >>> 3;
        int x = n == 0 ? Integer.MIN_VALUE : n * 1103515245 + 12345;
        switch (i & 7) {
            case 0: return integers(x, n);
            case 1: return wide(x, n);
            case 2: return counters(x);
            case 3: return text(n);
            case 4: return buffers(n);
            case 5: return collections(x);
            case 6: return directCycles(n);
            default: return boxed(x, n);
        }
    }
}
