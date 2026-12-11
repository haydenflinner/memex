// The upgrade page's logic — an external file so nina.family's header
// CSP (script-src 'self', no inline) covers it.
// The Stripe Payment Link for the $9.67 tier — create it in the Stripe
// dashboard (one subscription price, Payment Link, no extra fields) and
// paste the URL here. client_reference_id carries the account key into
// checkout.session.completed → POST /__billing/stripe.
const PAYMENT_LINK = "https://buy.stripe.com/REPLACE_ME";
// Until a real link is pasted above, the page takes no payment: the
// button stays off and says so, so nobody lands on a dead Stripe URL
// or pays into a webhook that isn't set up yet.
const OPEN = !PAYMENT_LINK.includes("REPLACE_ME");

const HEX64 = /^[0-9a-f]{64}$/i;
const qs = new URLSearchParams(location.search);
const pay = document.getElementById("pay");
const keyline = document.getElementById("keyline");
const input = document.getElementById("pk");

function setPk(pk) {
  if (!OPEN) {
    pay.removeAttribute("href");
    pay.style.opacity = ".45";
    pay.style.pointerEvents = "none";
    keyline.textContent = "Paid accounts are not open yet. Everything on the free tier works now.";
    input.disabled = true;
    return;
  }
  if (HEX64.test(pk || "")) {
    const u = new URL(PAYMENT_LINK);
    u.searchParams.set("client_reference_id", pk.toLowerCase());
    u.searchParams.set("prefilled_email", "");
    pay.href = u.toString();
    pay.style.opacity = "";
    pay.style.pointerEvents = "";
    keyline.textContent =
      "Paying for account " + pk.slice(0, 12) + "…. The 250 GB file space goes to this account.";
  } else {
    pay.removeAttribute("href");
    pay.style.opacity = ".45";
    pay.style.pointerEvents = "none";
    keyline.textContent =
      "Payment links your account — the 64-hex person id the app shows you. Open this page from the app, or paste it below.";
  }
}

setPk(qs.get("pk") || "");
input.addEventListener("input", () => setPk(input.value.trim()));
