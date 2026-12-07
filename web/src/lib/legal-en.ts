import type { LegalTexts } from "./legal";

const texts: LegalTexts = {
  noContact: "[contact address not set]",
  privacy: {
    title: "Privacy Policy",
    summary:
      "This page explains what personal data this BoothDex site handles, why, and for how long. The site shows no ads, uses no analytics or tracking, and doesn't sell your data.",
    sections: [
      {
        id: "operator",
        heading: "Who runs this site",
        body: [
          "This site is run by {operator}, who is responsible for the personal data it handles. For any question or request about your data, contact {contact}.",
          "BoothDex is open-source software, published at {source}. This policy describes how it works on this site.",
        ],
      },
      {
        id: "data",
        heading: "What we collect",
        body: [
          "When you use the site, whether or not you're signed in:",
          {
            list: [
              "Your IP address and browser details, which come with every request. They're used to deliver pages and to limit abusive traffic; the rate limits are kept in memory only.",
              "Sign-in attempts (by password or passkey), successful or not, and failed checks of your current password: the IP address and, if the account exists, its username, written to the server log to detect credential guessing and misuse.",
              "What you search for. When semantic search is on, the search text is sent to an AI provider to work out its meaning, with nothing that identifies you.",
              "Guestbook messages: the nickname and message you enter are shown to every visitor, with the time you posted. The IP address you post from is written to the server log to stop abuse; it isn't stored with the message. Before you post, Cloudflare Turnstile checks that you're not an automated program, so Cloudflare receives your IP address and browser details.",
              "If you make many requests in a short time, the site may ask for a Cloudflare Turnstile check before it answers more. Passing it gives you the usual limits for 10 minutes; Cloudflare receives your IP address and browser details.",
            ],
          },
          "When you create an account:",
          {
            list: [
              "Your username, display name and email address.",
              "Your password, stored only as an Argon2 hash that can't be turned back into the password.",
              "Your settings (such as language, currency, appearance and avatar), favourites, saved searches, the avatars you own and recently viewed items (the latest 500).",
              "For each device you sign in on: when you signed in, the browser (user agent), the IP address, the time and method of the most recent re-authentication (used for admin actions), and whether that sign-in or registration passed a Cloudflare Turnstile check. The first three let you tell your devices apart in Settings; while the site asks for the check, a device that passed keeps the usual limits. The time of your last sign-in is also recorded.",
              "Any passkeys you add to your account: a random WebAuthn user handle, and for each passkey its public key, credential ID, algorithm, the label you gave it, whether it is backed up, when it was created and when it was last used. The private key stays on your device or password manager and is never sent to this site.",
            ],
          },
        ],
      },
      {
        id: "cookies",
        heading: "Cookies and local storage",
        body: [
          "The site uses only the cookies and browser storage below. Each one is needed for the site to work or keeps a choice you made, so the site doesn't ask for consent. None of them track you across other sites.",
          {
            table: {
              columns: ["Name", "Type", "Purpose", "Kept for"],
              rows: [
                [
                  "session",
                  "Cookie",
                  "Keeps you signed in. Scripts can't read it.",
                  "30 days, or until you sign out",
                ],
                [
                  "pk_ctx",
                  "Cookie",
                  "Binds a passkey sign-in challenge to this browser. Scripts can't read it.",
                  "5 minutes",
                ],
                [
                  "pass",
                  "Cookie",
                  "Shows that you passed the verification the site asks for after many requests, so the usual limits apply. It holds your network's address range (the first three parts of an IPv4 address, or the first half of an IPv6 address) and an expiry. Scripts can't read it.",
                  "10 minutes",
                ],
                [
                  "settings",
                  "Cookie",
                  "Your language, currency and appearance, so pages arrive in them.",
                  "1 year",
                ],
                [
                  "searchHistory",
                  "Local storage",
                  "Your recent searches, for suggestions.",
                  "Until you clear it",
                ],
                [
                  "viewedItems",
                  "Local storage",
                  "Items you've opened. When you sign in, they move to your account.",
                  "Until you clear it",
                ],
                [
                  "myAvatar",
                  "Local storage",
                  "The avatar you picked last.",
                  "Until you clear it",
                ],
                [
                  "ownedAvatars",
                  "Local storage",
                  "The avatars you registered as yours in Settings while signed out. When you sign in, they move to your account; signing out clears them from this browser.",
                  "Until you clear it, sign in or sign out",
                ],
                [
                  "account",
                  "Local storage",
                  "Whether this browser is signed in, so the page looks right while it loads.",
                  "Until you sign out",
                ],
              ],
            },
          },
          "If the site is served through a network provider such as Cloudflare, that provider may set its own cookies to protect the site from attacks.",
          "You can delete all of these at any time in your browser's settings for this site.",
        ],
      },
      {
        id: "use",
        heading: "How we use it",
        body: [
          {
            list: [
              "To run the site and your account: search, favourites, saved searches and your settings on every device.",
              "To keep the site and your account secure, for example by limiting abuse and letting you sign out devices.",
              "To help you and to stop abuse: site administrators can see account details and signed-in devices when needed.",
            ],
          },
          "We don't use your data for advertising or profiling, and we never sell it. Where the GDPR applies, we rely on providing the service you signed up for and on our legitimate interest in keeping the site secure.",
        ],
      },
      {
        id: "sharing",
        heading: "Who else receives it",
        body: [
          {
            list: [
              "Hosting and network providers that run the servers and connections for this site.",
              "Cloudflare, whose Turnstile checks that guestbook messages, visitors who make many requests and, when the site asks for it, sign-ins and registrations don't come from automated programs. It receives your IP address and browser details.",
              "The AI provider used for semantic search and item translation. It receives search text and public item information, never your account details.",
              "Authorities, when the law requires it.",
            ],
          },
          "Item images are loaded through this site's own server, so BOOTH doesn't see what you browse here. Once you go to an item on BOOTH, BOOTH's privacy policy applies.",
          "These providers may process data in countries other than yours.",
        ],
      },
      {
        id: "retention",
        heading: "How long we keep it",
        body: [
          {
            list: [
              "Account data: until you delete your account.",
              "Signed-in devices: until you sign out or the session ends after 30 days. Ended sessions are deleted within an hour.",
              "Recently viewed items: the latest 500.",
              "Search text cached for semantic search: deleted after 90 days without use. It isn't linked to anyone.",
              "Server logs, including sign-in attempts: overwritten once they reach a small size limit.",
              "Guestbook messages: until an admin deletes them.",
            ],
          },
        ],
      },
      {
        id: "rights",
        heading: "Your choices and rights",
        body: [
          "You can change your settings at any time, and sign out other devices in Settings.",
          "You can delete your account at any time in Settings > Your data. This immediately removes its passkeys, devices, favourites, saved searches, owned avatars and viewing history.",
          "To have a guestbook message of yours deleted, contact {contact}.",
          "To get a copy of your data or correct it, or if you can't sign in to your account, contact {contact}.",
          "Depending on where you live (for example under the GDPR in the EU and UK, the APPI in Japan, PIPA in Korea or PIPL in China), you may have further rights, such as objecting to processing or complaining to a data protection authority.",
        ],
      },
      {
        id: "security",
        heading: "Security",
        body: [
          "Passwords and sign-in tokens are stored only as hashes, and passkeys store only their public key (the private key stays on your device or password manager), so even a copy of the database reveals no secret credential. Scripts can't read the sign-in cookie. No system is completely secure, so use a password you don't use anywhere else.",
        ],
      },
      {
        id: "children",
        heading: "Children",
        body: [
          "This site isn't intended for children. If you're under the age at which you can consent to the use of your data where you live (for example 16 in some EU countries, or 14 in Korea and China), don't create an account.",
        ],
      },
      {
        id: "changes",
        heading: "Changes to this policy",
        body: [
          "When this policy changes, the date at the top of this page changes with it.",
        ],
      },
    ],
  },
  terms: {
    title: "Terms of Use",
    summary:
      "These terms apply when you use this BoothDex site, run by {operator}. By using the site, you agree to them.",
    sections: [
      {
        id: "about",
        heading: "About BoothDex",
        body: [
          "BoothDex is an independent search index of items sold on BOOTH. It isn't affiliated with, endorsed by or sponsored by pixiv Inc., BOOTH or VRChat Inc. BOOTH and VRChat are trademarks of their respective owners.",
        ],
      },
      {
        id: "content",
        heading: "Item information",
        body: [
          "Item names, descriptions, images and prices belong to their creators and shops. They're shown here to help you find items, and every item links to its page on BOOTH.",
          "Information here may be out of date or wrong, and categories, avatar compatibility and translations are partly generated by AI. Check the BOOTH page before you buy.",
          "Purchases happen on BOOTH, under BOOTH's terms. This site isn't part of them and can't help with orders, payments or refunds.",
        ],
      },
      {
        id: "creators",
        heading: "For creators",
        body: [
          "Item information is copied from BOOTH and updated automatically, so changes you make on BOOTH appear here after the next update. Items no longer sold on BOOTH may stay here as archived entries.",
          "If you have a concern about how your items appear on this site, send the item's link to {contact}.",
        ],
      },
      {
        id: "accounts",
        heading: "Your account",
        body: [
          "Keep your password to yourself. You're responsible for what happens under your account.",
          "We may disable accounts that break these terms. You can stop using the site at any time and ask us to delete your account, as described in the {privacy}.",
        ],
      },
      {
        id: "use",
        heading: "Acceptable use",
        body: [
          {
            list: [
              "Don't attack the site or try to get around its rate limits or access controls.",
              "Don't scrape pages at a pace that burdens the site. Use the public API and RSS feeds within their limits instead.",
              "Don't post ads, other people's personal information or unlawful content in the guestbook. Admins may hide or delete any message.",
              "Don't use the site to break the law or violate the rights of others.",
            ],
          },
        ],
      },
      {
        id: "software",
        heading: "Open-source software",
        body: [
          "BoothDex is free software under the GNU Affero General Public License v3.0 or later. You can get the source code at {source}.",
        ],
      },
      {
        id: "warranty",
        heading: "No warranty",
        body: [
          "The site is provided as is, without warranties of any kind. To the extent the law allows, {operator} isn't liable for losses from using the site or relying on its information. Nothing in these terms limits rights you have under consumer protection laws.",
        ],
      },
      {
        id: "changes",
        heading: "Changes to these terms",
        body: [
          "These terms may change. The date at the top of this page shows the latest version, and if you keep using the site after a change, you accept the new terms.",
        ],
      },
      {
        id: "contact",
        heading: "Contact",
        body: ["For questions about these terms, contact {contact}."],
      },
    ],
  },
};

export default texts;
