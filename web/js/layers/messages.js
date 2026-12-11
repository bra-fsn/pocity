// Map-layer strings. Registered on import; T24 folds these into web/locales.
import { registerMessages } from "../i18n.js";

export const messages = {
  en: {
    "layer.rent.toggle": "Rentals",
    "layer.rent.aria": "Show rentals on the map",
    "layer.rent.from": "from {price}",
    "layer.broken.sign": "For sale — cheap!",
    "layer.broken.price": "{price}",
    "layer.auction.aria": "Auction",
    "layer.auction.left": "{time}",
    "layer.own.yours": "Yours",
    "layer.own.landmark": "Landmark",
    "layer.me.avatar": "Your avatar",
    "layer.me.zzz": "z",
    "layer.me.mood.happy": "Happy",
    "layer.me.mood.content": "Content",
    "layer.me.mood.hungry": "Hungry",
    "layer.me.mood.tired": "Tired",
    "layer.me.mood.bored": "Bored",
    "layer.me.mood.grumpy": "Grumpy",
  },
  hu: {
    "layer.rent.toggle": "Bérletek",
    "layer.rent.aria": "Bérletek megjelenítése a térképen",
    "layer.rent.from": "{price}-tól",
    "layer.broken.sign": "Eladó — olcsón!",
    "layer.broken.price": "{price}",
    "layer.auction.aria": "Árverés",
    "layer.auction.left": "{time}",
    "layer.own.yours": "A tiéd",
    "layer.own.landmark": "Nevezetesség",
    "layer.me.avatar": "Az avatárod",
    "layer.me.zzz": "z",
    "layer.me.mood.happy": "Vidám",
    "layer.me.mood.content": "Elégedett",
    "layer.me.mood.hungry": "Éhes",
    "layer.me.mood.tired": "Fáradt",
    "layer.me.mood.bored": "Unatkozik",
    "layer.me.mood.grumpy": "Morcos",
  },
};

registerMessages(messages);
