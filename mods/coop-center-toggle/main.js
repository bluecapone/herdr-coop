// herdr-coop: the Terminals | Board switch from Command Center's tab bar (cc-tabs), on its own so it
// can sit in the sidebar. Selects the child of the `center` stack (props.stack, default "center").
import { View, div, svg } from "gpui-kit";
import { h_flex } from "gpui-base";
import { layout, props, run, theme } from "herdr";

const find = (node, id) => {
  if (node?.id === id) return node;
  for (const child of node?.children ?? []) { const f = find(child, id); if (f) return f; }
  return null;
};

export default class CenterToggle extends View {
  init(p) {
    this.stack = (p ?? props())?.stack ?? "center";
  }

  render() {
    const t = theme();
    const active = find(layout(), this.stack)?.active ?? "main";
    const seg = (id, label, icon) => h_flex().id(`center-${id}`).flex_1().min_w(0).h(24).px(9).gap(5).items_center().justify_center()
      .rounded(5).text_size(12)
      .bg(active === id ? t.selected : t.chrome).text_color(active === id ? t.foreground : t.muted)
      .hover((s) => s.bg(t.hover))
      .on_click(() => run("layout.select", { stack: this.stack, child: id }))
      .child(svg(icon).size(13).flex_none()).child(div().truncate().child(label));
    return h_flex().size_full().px(10).items_center().bg(t.chrome)
      .child(h_flex().w_full().p(2).gap(2).rounded(7).border_1().border_color(t.border)
        .child(seg("main", "Terminals", "mods/coop-center-toggle/terminal.svg"))
        .child(seg("board", "Board", "mods/coop-center-toggle/board.svg")));
  }
}
