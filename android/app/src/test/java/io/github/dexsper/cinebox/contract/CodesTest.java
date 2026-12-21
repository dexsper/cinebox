package io.github.dexsper.cinebox.contract;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;

import org.junit.Test;

public class CodesTest {
    private enum Shape implements Coded {
        ROUND(4),
        SQUARE(7);

        private final int code;

        Shape(int code) {
            this.code = code;
        }

        @Override
        public int code() {
            return code;
        }
    }

    @Test
    public void shouldFindTheConstantByItsCode() {
        assertEquals(Shape.SQUARE, Codes.find(Shape.class, 7));
    }

    @Test
    public void shouldFindNothingForAnUnknownCode() {
        assertNull(Codes.find(Shape.class, 5));
    }

    @Test
    public void shouldFallBackForAnUnknownCode() {
        assertEquals(Shape.ROUND, Codes.findOr(Shape.class, 5, Shape.ROUND));
    }
}
