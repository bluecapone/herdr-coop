// herdr-coop: the Asks detection engine without a tab bar.
// sachin-philip/herdr-agent-ask runs its Engine inside `tabs-asks`, a clone of Herdr's shipped tab
// bar that also shows and hides the right panel per space. herdr-coop has its own tab bar
// (better-tabs), so this mod hosts the same Engine in a 0 px block and draws nothing.
// engine.js, parse.js and state.js are upstream's mods/tabs-asks/ files, unchanged.
import { View, div } from "gpui-kit";
import { nextCommand, checking } from "herdr";
import { Engine } from "./engine.js";
import { loadConfig } from "./state.js";

export default class AsksEngine extends View {
  init(_props, cx) {
    this.engine = new Engine();
    if (checking()) return;
    const config = (cx) => cx.spawn(async (cx) => { this.engine.config = await loadConfig(); this.engine._backend = undefined; this.engine._codex = undefined; });
    config(cx);
    cx.timer.every(30000, config);
    cx.timer.every(1000, (cx) => this.engine.tick(cx));
    cx.spawn(async () => {
      for (;;) if ((await nextCommand()) === "recheck") this.engine.recheck();
    });
  }

  render() {
    return div();
  }
}
