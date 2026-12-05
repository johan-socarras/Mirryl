package dev.mirador.agent;

/**
 * What the video agent does when the real display changes size.
 *
 * Pure arithmetic, kept apart from {@link VideoStreamMain} so it can be checked
 * on a desktop JVM without an Android runtime, like {@link SizeLadder}.
 *
 * Two kinds of change reach the capture:
 *
 * <ul>
 *   <li><b>A turn</b>: the same panel, width and height swapped. The capture
 *       keeps its exact size, swapped too - the pixel count, and with it the
 *       bit rate the host chose, stay the same. This is what every release
 *       before this class did, and it still does exactly that.</li>
 *   <li><b>A new shape</b>: anything else. A foldable opening or closing, a
 *       phone switching to its cover screen, `wm size` changed while
 *       mirroring. The orientation may not change at all, so a watcher that
 *       only compared "wide or tall" never noticed, and Android went on
 *       composing the new screen shrunk inside the old frame: a small or
 *       black mirror. The capture is rebuilt at the new display's aspect,
 *       its long edge no larger than the one the host asked for at the start
 *       and never larger than the display itself.</li>
 * </ul>
 */
final class DisplayShape {
    private DisplayShape() {
    }

    /** Whether the display is no longer the size it was; null on either side means "cannot tell". */
    static boolean changed(int[] before, int[] after) {
        if (before == null || after == null) {
            return false;
        }
        return before[0] != after[0] || before[1] != after[1];
    }

    /** Whether {@code after} is {@code before} turned on its side, and nothing else. */
    static boolean isTurn(int[] before, int[] after) {
        if (before == null || after == null) {
            return false;
        }
        return before[0] == after[1] && before[1] == after[0] && before[0] != before[1];
    }

    /**
     * The capture size after the display went from {@code before} to {@code after}.
     *
     * @param width the capture's current width
     * @param height the capture's current height
     * @param requestedLongEdge the long edge the host asked for when the session started
     * @param before the display the current capture was built for, or null if unknown
     * @param after the display now, or null if it cannot be read
     */
    static int[] next(
            int width,
            int height,
            int requestedLongEdge,
            int[] before,
            int[] after) {
        if (after == null) {
            return new int[] {width, height};
        }
        if (before == null || isTurn(before, after) || !changed(before, after)) {
            return oriented(width, height, after);
        }
        int displayLong = Math.max(after[0], after[1]);
        int longEdge = Math.min(requestedLongEdge, displayLong);
        return SizeLadder.scaleToLongEdge(after[0], after[1], longEdge);
    }

    /**
     * The capture size turned to match the display: wide for a wide display,
     * tall for a tall one, the same two numbers either way.
     */
    static int[] oriented(int width, int height, int[] display) {
        if (display == null) {
            return new int[] {width, height};
        }
        boolean displayIsWide = display[0] > display[1];
        boolean captureIsWide = width > height;
        if (displayIsWide == captureIsWide) {
            return new int[] {width, height};
        }
        return new int[] {height, width};
    }
}
