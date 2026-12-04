// Coop Button: one icon button that runs one app command, for a small layout block.
// props: { icon: "mods/<mod>/<name>.svg", label: "tooltip", command: "mod.open", args: {...}, hairline: true }
// `hairline` draws the top border the Power Tools sidebar footer has, so the button sits in that row.
import { View, svg } from "gpui-kit";
import { h_flex } from "gpui-base";
import { props, run, theme } from "herdr";

export default class CoopButton extends View {
  render() {
    const t = theme(), p = props() ?? {};
    const button = h_flex().id("coop-button").size(26).flex_none().items_center().justify_center().rounded(7)
      .text_color(t.dim).hover(s => s.bg(t.hover).text_color(t.foreground)).cursor_pointer()
      .tooltip(p.label ?? p.command ?? "")
      .on_mouse_down("left", (_e, cx) => cx.stop_propagation())
      .on_click(() => p.command && run(p.command, p.args ?? {}))
      .child(svg(p.icon ?? "mods/coop-button/sliders.svg").size(15).flex_none());
    return h_flex().size_full().items_center().justify_center()
      .when(p.hairline === true, el => el.border_t(1).border_color(t.border))
      .child(button);
  }
}
