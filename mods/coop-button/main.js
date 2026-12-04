// Coop Button: one button that runs one app command, for a small layout block.
// props: { icon: "mods/<mod>/<name>.svg", label: "tooltip", text: "shown beside the icon",
//          command: "mod.open", args: {...}, hairline: true }
// With `text` it is a full-width row (icon + text, like a sidebar entry); without, a centered icon.
// `hairline` draws a top border, as the Power Tools sidebar footer has.
import { View, svg, div } from "gpui-kit";
import { h_flex } from "gpui-base";
import { props, run, theme } from "herdr";

export default class CoopButton extends View {
  render() {
    const t = theme(), p = props() ?? {};
    const glyph = svg(p.icon ?? "mods/coop-button/sliders.svg").size(15).flex_none();
    const base = h_flex().id("coop-button").items_center().rounded(7).cursor_pointer()
      .text_color(p.text ? t.muted : t.dim).hover(s => s.bg(t.hover).text_color(t.foreground))
      .tooltip(p.label ?? p.text ?? p.command ?? "")
      .on_mouse_down("left", (_e, cx) => cx.stop_propagation())
      .on_click(() => p.command && run(p.command, p.args ?? {}));
    const button = p.text
      ? base.h(28).flex_1().min_w(0).px(8).gap(9).text_size(12.5).child(glyph).child(div().min_w(0).truncate().child(p.text))
      : base.size(26).flex_none().justify_center().child(glyph);
    return h_flex().size_full().items_center().px(p.text ? 8 : 0).when(!p.text, el => el.justify_center())
      .when(p.hairline === true, el => el.border_t(1).border_color(t.border))
      .child(button);
  }
}
