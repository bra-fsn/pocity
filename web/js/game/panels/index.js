// Side-effect module. T19 imports this once; registration is synchronous
// against the panel host in web/js/game/panels-registry.js.

import "./messages.js";
import { registerPanel } from "../panels-registry.js";
import { avatarPanel } from "./avatar.js";
import { todayPanel } from "./today.js";
import { diaryPanel } from "./diary.js";
import { placesPanel } from "./places.js";
import { businessPanel } from "./business.js";
import { rentalsPanel } from "./rentals.js";
import { walletPanel } from "./wallet.js";
import { civicPanel } from "./civic.js";
import { inboxPanel } from "./inbox.js";

export const PANELS = [
  avatarPanel,
  todayPanel,
  diaryPanel,
  placesPanel,
  businessPanel,
  rentalsPanel,
  walletPanel,
  civicPanel,
  inboxPanel,
];

for (const panel of PANELS) registerPanel(panel);
