// Coop Prompts: a row of buttons, each typing its text into the focused terminal and pressing Enter (`hc send`).
// props: { prompts: [{ text: "continue", label?: "shown on the button" }] }
// Without props: "whats next?", "status", "continue".
import { View, div } from "gpui-kit";
import { h_flex } from "gpui-base";
import { props, theme, focused, hc } from "herdr";

const DEFAULTS = [{ text: "whats next?" }, { text: "status" }, { text: "continue" }];

export default class CoopPrompts extends View {
  error = null;

  send(text, cx) {
    const f = focused();
    const target = f?.shown ?? f?.terminal;
    this.error = null;
    if (!target) { this.flash("No terminal focused", cx); return; }
    cx.spawn(async (cx) => {
      const r = await hc(["send", target, text]).catch((e) => ({ code: 1, stderr: String(e.message ?? e) }));
      if (r.code !== 0) this.flash((r.stderr || r.stdout || "Couldn't send it").trim().split("\n")[0], cx);
    });
  }

  // Shown beside the buttons until the next send or a click on it.
  flash(message, cx) { this.error = message; cx.notify(); }

  render() {
    const t = theme(), list = props()?.prompts ?? DEFAULTS;
    const row = h_flex().size_full().items_center().gap(6).px(8);
    list.forEach((p, i) => row.child(
      div().id(`prompt-${i}`).h(20).px(9).flex_none().flex().items_center().rounded(5)
        .border(1).border_color(t.border).text_size(11.5).text_color(t.muted).cursor_pointer()
        .hover((s) => s.bg(t.hover).text_color(t.foreground))
        .tooltip(`Send "${p.text}" + Enter to the focused terminal`)
        .on_mouse_down("left", (_e, cx) => cx.stop_propagation())
        .on_click((_e, cx) => this.send(p.text, cx))
        .child(p.label ?? p.text)));
    if (this.error) row.child(div().id("prompt-error").min_w(0).truncate().cursor_pointer()
      .on_click((_e, cx) => { this.error = null; cx.notify(); }).text_size(11.5).text_color(t.blocked ?? t.muted).child(this.error));
    return row;
  }
}
