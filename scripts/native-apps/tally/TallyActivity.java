package dev.surface.tally;

import android.app.Activity;
import android.os.Bundle;
import android.view.View;
import android.widget.TextView;

public class TallyActivity extends Activity implements View.OnClickListener {
    private int guests;
    private TextView count;

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        setContentView(R.layout.main);
        count = findViewById(R.id.count);
        findViewById(R.id.add).setOnClickListener(this);
        findViewById(R.id.remove).setOnClickListener(this);
        findViewById(R.id.reset).setOnClickListener(this);
    }

    @Override public void onClick(View sender) {
        if (sender.getId() == R.id.add) guests++;
        if (sender.getId() == R.id.remove && guests > 0) guests--;
        if (sender.getId() == R.id.reset) guests = 0;
        count.setText("Guests inside · " + guests);
    }
}
