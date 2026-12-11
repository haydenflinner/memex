package family.nina.app;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.RectF;
import android.util.AtomicFile;
import android.view.MotionEvent;
import android.view.View;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;

/** Local paper: no page id, WebView, identity, export or network callback. */
final class PrivateDrawing extends View {
    private static final int WIDTH = 900, HEIGHT = 1200;
    private final AtomicFile file;
    private final Bitmap sheet = Bitmap.createBitmap(WIDTH, HEIGHT, Bitmap.Config.ARGB_8888);
    private final Canvas paper = new Canvas(sheet);
    private final Paint pen = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF bounds = new RectF();
    private Bitmap undo;
    private int pointer = -1;
    private float lastX, lastY;
    private Runnable onSaveError = () -> {};

    PrivateDrawing(Context context) {
        super(context);
        file = new AtomicFile(new File(context.getFilesDir(), "private-drawing.png"));
        setContentDescription("Private drawing canvas");
        setBackgroundColor(0xffdddddd);
        sheet.eraseColor(Color.WHITE);
        pen.setStrokeCap(Paint.Cap.ROUND);
        usePen(0xff25252e);
        try (var in = file.openRead()) {
            Bitmap saved = BitmapFactory.decodeStream(in);
            if (saved != null) {
                paper.drawBitmap(saved, null, new RectF(0, 0, WIDTH, HEIGHT), null);
                saved.recycle();
            }
        } catch (IOException ignored) {}
    }

    void onSaveError(Runnable action) { onSaveError = action; }

    void usePen(int color) {
        pen.setColor(color);
        pen.setStrokeWidth(color == Color.WHITE ? 28 : 6);
    }

    void undo() {
        if (undo == null || pointer != -1) return;
        paper.drawBitmap(undo, 0, 0, null);
        undo.recycle();
        undo = null;
        invalidate();
        save();
    }

    @Override protected void onSizeChanged(int w, int h, int oldw, int oldh) {
        float scale = Math.min((float) w / WIDTH, (float) h / HEIGHT);
        float x = (w - WIDTH * scale) / 2, y = (h - HEIGHT * scale) / 2;
        bounds.set(x, y, w - x, h - y);
    }

    @Override protected void onDraw(Canvas canvas) {
        canvas.drawBitmap(sheet, null, bounds, null);
    }

    @Override public boolean onTouchEvent(MotionEvent event) {
        int action = event.getActionMasked();
        if (action == MotionEvent.ACTION_DOWN) {
            if (!bounds.contains(event.getX(), event.getY())) return false;
            if (undo != null) undo.recycle();
            undo = sheet.copy(Bitmap.Config.ARGB_8888, false);
            pointer = event.getPointerId(0);
            lastX = sheetX(event.getX());
            lastY = sheetY(event.getY());
            paper.drawPoint(lastX, lastY, pen);
            invalidate();
        } else if (action == MotionEvent.ACTION_MOVE) {
            int i = event.findPointerIndex(pointer);
            if (i < 0) return true;
            for (int h = 0; h < event.getHistorySize(); h++)
                line(event.getHistoricalX(i, h), event.getHistoricalY(i, h));
            line(event.getX(i), event.getY(i));
        } else if (action == MotionEvent.ACTION_CANCEL
                || ((action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_POINTER_UP)
                && event.getPointerId(event.getActionIndex()) == pointer)) {
            if (pointer != -1) {
                if (action != MotionEvent.ACTION_CANCEL)
                    line(event.getX(event.getActionIndex()), event.getY(event.getActionIndex()));
                pointer = -1;
                save();
            }
        }
        return true;
    }

    private float sheetX(float x) { return (x - bounds.left) * WIDTH / bounds.width(); }
    private float sheetY(float y) { return (y - bounds.top) * HEIGHT / bounds.height(); }

    private void line(float x, float y) {
        float nextX = sheetX(x), nextY = sheetY(y);
        paper.drawLine(lastX, lastY, nextX, nextY, pen);
        lastX = nextX;
        lastY = nextY;
        invalidate();
    }

    void finishStroke() {
        if (pointer != -1) {
            pointer = -1;
            save();
        }
    }

    private void save() {
        FileOutputStream out = null;
        try {
            out = file.startWrite();
            if (!sheet.compress(Bitmap.CompressFormat.PNG, 100, out)) throw new IOException("drawing encoding failed");
            file.finishWrite(out);
        } catch (IOException e) {
            file.failWrite(out);
            onSaveError.run();
        }
    }
}
