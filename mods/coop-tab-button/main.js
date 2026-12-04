// Coop Tab Button: a tab-bar button that shows a mod in a tab of its own. In the shown space it
// selects the tab already showing that mod under that name, or opens one.
// props: { label: "Map", icon: "mods/<mod>/<name>.svg", iconColor: false,
//          mod: "agenttrail", props: {...the mod's props}, name: "Map" (the tab's name; default label) }
import { View, svg, image, div } from "gpui-kit";
import { h_flex } from "gpui-base";
import { panes, props, run, spaces, theme } from "herdr";

export function openTab(p) {
  const name = p.name ?? p.label;
  const space = spaces().find((s) => s.active);
  const open = space?.tabs.find((t) => t.name === name && panes().some((x) => x.tab === t.id && x.mod === p.mod));
  if (open) return run("tab.select", { id: open.id });
  return run("tab.new", { name, mod: p.mod, props: p.props ?? {} });
}

export default class CoopTabButton extends View {
  render() {
    const t = theme(), p = props() ?? {};
    const name = p.name ?? p.label;
    const space = spaces().find((s) => s.active);
    const shown = space?.tabs.find((x) => x.active)?.name === name;
    const glyph = p.icon ? (p.iconColor ? image(p.icon) : svg(p.icon)).size(14).flex_none() : null;
    return h_flex().size_full().items_center().justify_center().px(6).child(
      h_flex().id("coop-tab-button").h(28).px(10).gap(6).items_center().rounded(7).cursor_pointer()
        .text_size(12.5).text_color(shown ? t.foreground : t.muted).when(shown, (el) => el.bg(t.selected))
        .hover((s) => s.bg(t.hover).text_color(t.foreground))
        .tooltip(p.tooltip ?? `Open ${p.label} in a tab`)
        .on_mouse_down("left", (_e, cx) => cx.stop_propagation())
        .on_click(() => p.mod && openTab(p))
        .when(Boolean(glyph), (el) => el.child(glyph))
        .child(div().child(p.label ?? "")));
  }
}
