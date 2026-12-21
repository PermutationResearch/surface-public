package demo;
import android.app.Activity;
import android.os.Bundle;
import android.widget.TextView;

public class Welcome extends Activity {
    public void onCreate(Bundle state) {
        super.onCreate(state);
        TextView text = new TextView(this);
        text.setText("Hello from Android");
        setContentView(text);
    }
}
