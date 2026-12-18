package probe;

final class ValueCasesExtra {
    static String integers(int x, int d) {
        // MIN_VALUE / -1 проверяем напрямую, а для точных операций исключаем переполнение.
        int safe = x == Integer.MIN_VALUE ? x + 1 : x;
        return "/" + Math.absExact(safe) + "/" + Math.divideExact(safe, d)
            + "/" + Math.floorDivExact(safe, d) + "/" + Math.ceilDivExact(safe, d)
            + "/" + Math.ceilDiv(x, d) + "/" + Math.ceilMod(x, d)
            + "/" + Math.multiplyFull(x, d) + "/" + Math.clamp((long)x * d, -1_000_000_000, 1_000_000_000);
    }

    static String wide(long a, int d) {
        // |d| от 1 до 31. Делитель шире int, при MIN_VALUE деление без остатка.
        long b = ((long)d << 32) + (a & 1);
        return "/" + Math.absExact(a == Long.MIN_VALUE ? a + 1 : a)
            + "/" + Math.divideExact(a, b) + "/" + Math.floorDivExact(a, b) + "/" + Math.ceilDivExact(a, b)
            + "/" + Math.ceilDiv(a, b) + "/" + Math.ceilMod(a, b)
            + "/" + Math.floorDiv(a, d) + "/" + Math.floorMod(a, d)
            + "/" + Math.ceilDiv(a, d) + "/" + Math.ceilMod(a, d)
            + "/" + Math.multiplyExact(a >> 6, d) + "/" + Math.multiplyHigh(a, b)
            + "/" + Math.unsignedMultiplyHigh(a, b) + "/" + Math.clamp(a, -4_294_967_296L, 4_294_967_296L);
    }
}
