package android.graphics;

import android.content.res.AssetManager;
import android.util.Size;
import java.io.ByteArrayInputStream;
import java.io.File;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.file.Files;
import javax.imageio.ImageIO;

// Read the actual image header and pixels. Android's target sizing is outside this test.
public class ImageDecoder {
    public record Source(File file, byte[] bytes) {}
    public record ImageInfo(Size size, String mimeType) {
        public Size getSize() { return size; }
        public String getMimeType() { return mimeType; }
    }
    public void setAllocator(int allocator) {}
    public void setMemorySizePolicy(int policy) {}
    public void setTargetSize(int width, int height) {}

    public interface OnHeaderDecodedListener {
        void onHeaderDecoded(ImageDecoder decoder, ImageInfo info, Source source);
    }

    public static Source createSource(AssetManager assets, String path) {
        return new Source(new File(assets.root(), path), null);
    }

    public static Source createSource(ByteBuffer buffer) {
        byte[] bytes = new byte[buffer.remaining()];
        buffer.get(bytes);
        return new Source(null, bytes);
    }

    public static Bitmap decodeBitmap(Source source, OnHeaderDecodedListener listener) throws IOException {
        try (var bytes = source.file() != null
                ? Files.newInputStream(source.file().toPath())
                : new ByteArrayInputStream(source.bytes());
             var input = ImageIO.createImageInputStream(bytes)) {
            var readers = ImageIO.getImageReaders(input);
            if (!readers.hasNext()) throw new IOException("invalid image");
            var reader = readers.next();
            try {
                reader.setInput(input);
                int width = reader.getWidth(0);
                int height = reader.getHeight(0);
                String mime = reader.getOriginatingProvider().getMIMETypes()[0];
                listener.onHeaderDecoded(new ImageDecoder(), new ImageInfo(new Size(width, height), mime), source);
                var bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888);
                reader.read(0).getRGB(0, 0, width, height, bitmap.pixels, 0, width);
                return bitmap;
            } finally {
                reader.dispose();
            }
        }
    }
}
