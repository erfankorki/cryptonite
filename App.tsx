import { mount, resource, Text, View, type JSX } from "nsh";
import { Window } from "nsh/desktop";
import { Feed } from "cryptonite-tui";
import { DryRunSwitch, Executions } from "./src/ui/Executions";
import { Logs } from "./src/ui/Logs";
import { Opportunities } from "./src/ui/Opportunities";
import { OrderBook } from "./src/ui/OrderBook";
import { WalletPanel } from "./src/ui/Wallet";
import { errorClass, mutedClass } from "./src/ui/controls";

function Pane(props: { title: string; children?: JSX.Element }) {
  return (
    <View class="flex-1 gap-2 rounded-md border border-border bg-card p-3">
      {props.title ? <Text class="text-sm font-semibold text-foreground">{props.title}</Text> : null}
      {props.children}
    </View>
  );
}

mount(() => {
  const feed = resource(() => Feed.orderBooks());
  const wallets = resource(() => Feed.wallets());
  const totals = resource(() => Feed.totals());
  const executions = resource(() => Feed.executions());
  const charges = resource(() => Feed.charges());
  const logs = resource(() => Feed.logs());
  const dryRun = resource(() => Feed.dryRun());
  return (
    <Window id="main">
      <View class="flex-1 bg-background">
        <View class="flex-row items-center gap-2 border-b border-border bg-card px-3 py-2">
          <Text class="flex-1 text-sm font-semibold text-foreground">Cryptonite</Text>
          <Logs logs={() => logs()?.()} />
          <DryRunSwitch />
        </View>
        <View class="flex-1 grid grid-cols-2 grid-rows-2 gap-2 p-2">
          <Pane title="Order book">
            <If
              when={feed()}
              else={<Text class={feed.error() ? errorClass : mutedClass}>{feed.error() ? String(feed.error()) : "Loading…"}</Text>}
            >
              {(board) => <OrderBook board={board()} />}
            </If>
          </Pane>
          <Pane title="Wallets">
            <If
              when={wallets()}
              else={
                <Text class={wallets.error() ? errorClass : mutedClass}>
                  {wallets.error() ? String(wallets.error()) : "Loading…"}
                </Text>
              }
            >
              {(board) => <WalletPanel wallets={board()} totals={() => totals()?.()} />}
            </If>
          </Pane>
          <Pane title="Executions">
            <Executions rows={() => executions()?.()} charges={() => charges()?.()} />
          </Pane>
          <Pane title="Opportunities">
            <If
              when={feed()}
              else={<Text class={feed.error() ? errorClass : mutedClass}>{feed.error() ? String(feed.error()) : "Loading…"}</Text>}
            >
              {(board) => (
                <Opportunities
                  board={board()}
                  dryRun={() => dryRun()?.() ?? true}
                />
              )}
            </If>
          </Pane>
        </View>
      </View>
    </Window>
  );
});
