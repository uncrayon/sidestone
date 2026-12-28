import { saveSettings } from "../../lib/store";
import type { Layers, Settings } from "../../lib/types";
import { Group, Row, Segments, SwitchRow } from "./parts";

const LAYERS: [keyof Layers, string, string][] = [
  ["territory", "Territory", "Who is likely to own each point"],
  ["opportunities", "Opportunities", "Places that are worth the most now"],
  ["danger", "Groups in danger", "Weak groups and stones in atari"],
  ["mistakes", "Mistakes", "Marks moves that cost too much"],
  ["bestMoves", "Best moves", "The moves the engine likes. During a game they show only if layers always show"],
];

export function Look({ settings: s }: { settings: Settings }) {
  const layer = ([key, title, text]: [keyof Layers, string, string?]) => (
    <SwitchRow key={key} title={title} text={text} checked={s.layers[key]} onChange={(on) => void saveSettings({ layers: { ...s.layers, [key]: on } })} />
  );
  return (
    <>
      <h1 className="go-title-1">Board and appearance</h1>
      <Group label="Layers on the board">
        <Row title="Show layers during a game" text={s.layersWhilePlaying === "always" ? "Always. This gives more of the answer away" : "Only after you ask for a hint. You learn more if you look first"}>
          <Segments label="Show layers during a game" value={s.layersWhilePlaying} options={[{ value: "hint", name: "After a hint" }, { value: "always", name: "Always" }]} onChange={(layersWhilePlaying) => void saveSettings({ layersWhilePlaying })} />
        </Row>
        {LAYERS.map(layer)}
      </Group>
      <Group label="Board">
        {layer(["coordinates", "Coordinates", "Letters and numbers around the board"])}
        {layer(["moveNumbers", "Move numbers", "On every stone"])}
      </Group>
      <Group label="Appearance">
        <Row title="Style">
          <Segments label="Style" value={s.theme} options={[{ value: "system", name: "Follow the system" }, { value: "light", name: "Light" }, { value: "dark", name: "Dark" }]} onChange={(theme) => void saveSettings({ theme })} />
        </Row>
      </Group>
    </>
  );
}
