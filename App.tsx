import { mount, resource, Text, View, type JSX } from "nsh";
import { Window } from "nsh/desktop";
import { Feed } from "cryptonite-tui";
import { OrderBook } from "./src/ui/OrderBook";

function Pane(props: { title: string; children?: JSX.Element }) {
  return (
    <View class="flex-1 border p-3 gap-1">
      {props.title ? <Text class="font-bold">{props.title}</Text> : null}
      {props.children}
    </View>
  );
}

mount(() => {
  const feed = resource(() => Feed.orderBooks());
  return (
    <Window id="main">
      <View class="flex-1 grid grid-cols-2 grid-rows-2">
        <Pane title="Order book">
          <If when={feed()} else={<Text>{feed.error() ? String(feed.error()) : "Loading…"}</Text>}>
            {(board) => <OrderBook board={board()} />}
          </If>
        </Pane>
        <Pane title="Wallets" />
        <Pane title="Charts and reports" />
        <Pane title="Other" />
      </View>
    </Window>
  );
});
