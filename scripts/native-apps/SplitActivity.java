package dev.surface.split;

import android.app.Activity;
import android.os.Bundle;
import android.view.View;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.TextView;

public class SplitActivity extends Activity implements View.OnClickListener {
    private EditText bill, party;
    private TextView total;
    private LinearLayout stack;

    private EditText field(String title) {
        TextView caption = new TextView(this);
        caption.setText(title);
        stack.addView(caption);
        EditText input = new EditText(this);
        input.setHint(title);
        input.setInputType(2);
        stack.addView(input);
        return input;
    }

    private void choice(String title, int percent) {
        Button action = new Button(this);
        action.setText(title);
        action.setId(percent);
        action.setOnClickListener(this);
        stack.addView(action);
    }

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        stack = new LinearLayout(this);
        stack.setOrientation(LinearLayout.VERTICAL);
        stack.setPadding(32, 60, 32, 32);
        setContentView(stack);
        bill = field("Bill in whole dollars");
        party = field("Number of people");
        choice("Split with 15% tip", 15);
        choice("Split with 18% tip", 18);
        choice("Split with 20% tip", 20);
        total = new TextView(this);
        total.setText("Choose a tip to split the check");
        stack.addView(total);
        choice("Clear", 100);
    }

    private int amount(EditText input) {
        String value = input.getText().toString();
        if (value.isEmpty() || value.length() > 6) return 0;
        return Integer.parseInt(value);
    }

    @Override public void onClick(View source) {
        int tip = source.getId();
        if (tip == 100) {
            bill.setText("");
            party.setText("");
            total.setText("Choose a tip to split the check");
            return;
        }
        int dollars = amount(bill);
        int people = amount(party);
        if (dollars < 1 || people < 1) {
            total.setText("Enter a bill and a party size");
            return;
        }
        int share = (dollars * (100 + tip) + people / 2) / people;
        total.setText("$" + share / 100 + "." + (share % 100 < 10 ? "0" : "") + share % 100 + " per person");
    }
}
