# 🛒 Brand NFT Marketplace  
### Fractional NFTs meet Metaplex Core on Solana

---

## 🌈 Story: The Metaplex Magic Marketplace

Imagine a world where digital collectibles are more than just rare treasures locked away by a single owner.  
On the **Brand NFT Marketplace**, powered by **Metaplex Core**, creators can mint NFTs, organize them into collections, and unlock **fractional ownership** for their fans.  
Let’s follow the journey of **Alex**, a digital artist, and their fans:

> **Alex** mints a new NFT using Metaplex Core, embedding rich metadata and royalty rules.  
> The NFT is listed on the marketplace and split into 1,000 fractions.  
> **Sam** and **Taylor** each buy a handful of fractions, becoming co-owners.  
> As the NFT’s popularity grows, the price of fractions rises automatically.  
> One day, **Taylor** buys out the whole NFT, triggering a buyout.  
> Sam and other fraction holders redeem their share of the sale, and Alex receives their royalties — all handled by Metaplex plugins.  
> The marketplace treasury gets its share, funding future rewards and features.  
> Everyone wins! 🎉

---

## 🏗️ Architecture: Metaplex + Fractionalization

### 🧩 **Metaplex Core Integration**
- **Mint NFTs & Collections:**  
  Uses Metaplex Core’s CPI builders to create collections and assets, ensuring rich metadata, royalty plugins, and update authorities.
- **Royalties:**  
  Creators set royalty splits using Metaplex’s plugin system, so every sale rewards the right people.

### 🪙 **Fractional Ownership**
- **Fraction Minting:**  
  NFTs are split into fungible SPL tokens (“fractions”), distributed to the owner, community, and treasury.
- **Escrow:**  
  NFTs are held in secure escrow accounts, managed by the marketplace PDA.
- **Dynamic Pricing:**  
  Fraction prices update automatically using bonding curve math.

### 💸 **Trading & Buyouts**
- **Buy/Sell Fractions:**  
  Fans trade fractions, with payments handled by a secure vault PDA.
- **Buyout:**  
  Anyone can buy the whole NFT at the current price, triggering redemption for all fraction holders.
- **Royalties & Treasury Sweep:**  
  Metaplex plugins ensure creators and treasury wallets get their fair share.

---

## 🚀 How It Works

1. **Initialize Marketplace:**  
   Set up the marketplace, vault, and treasury wallet.

2. **Create Collection (Metaplex):**  
   Artists create collections with names and URIs, tracked on-chain.

3. **Mint NFT (Metaplex):**  
   NFTs are minted and linked to collections, with full metadata and royalty rules.

4. **List NFT & Fractionalize:**  
   NFT is split into fractions and listed.  
   Owner, community, and treasury get their shares.

5. **Buy/Sell Fractions:**  
   Fans trade fractions. Prices update automatically.

6. **Buyout:**  
   Someone buys the whole NFT. Fraction holders redeem their share.

7. **Royalties & Treasury Sweep:**  
   Creators and treasury receive their rewards, powered by Metaplex plugins.

---

## 🧠 Program Structure

- **Accounts:**  
  - `Marketplace`: Main state, tracks authority, treasury, counts.
  - `Vault`: Secure lamport vault for payments.
  - `CollectionInfo`: Metadata for collections (Metaplex).
  - `NFTMetadata`: Metadata for NFTs (Metaplex).
  - `ListedNFT`: State for listed NFTs and their fractions.

- **Instructions:**  
  - `initialize_marketplace`
  - `create_collection` (Metaplex CPI)
  - `mint_nft` (Metaplex CPI)
  - `set_royalties` (Metaplex plugin)
  - `list_nft` (fractionalize)
  - `buy_fraction` / `sell_fraction`
  - `buy_nft`
  - `redeem_fractions`
  - `sweep_treasury_share`

- **Events & Errors:**  
  - Emitted for every major action (listing, price update, sale, royalties).
  - Custom error codes for robust validation.

- **Pricing Helpers:**  
  - Bonding curve math for dynamic pricing.

---

## ✨ Why Metaplex + Fractional NFTs?

- **Rich Metadata:**  
  Metaplex Core ensures every NFT and collection is packed with info and rules.
- **Royalties:**  
  Creators earn from every sale, split however they want.
- **Accessibility:**  
  Fans can own a piece of rare art.
- **Liquidity:**  
  Trade fractions anytime.
- **Community:**  
  Reward fans and contributors.
- **Security:**  
  All state and logic are on-chain, with PDAs and Metaplex plugins.

---

## 🛠️ Developer Notes

- Built with [Anchor](https://project-serum.github.io/anchor/) for Solana.
- Deep integration with [Metaplex Core](https://github.com/metaplex-foundation/core) for advanced NFT features.
- All state and logic are on-chain for transparency and security.

---

## 📚 Dive Deeper

Check out the code for detailed account structures, instruction flows, and pricing math.  
Feel free to reach out or contribute — let’s build the future of NFT ownership together! 🚀

---

**Happy Fractionalizing with Metaplex!** 🖼️🧩

---