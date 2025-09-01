// tests/marketplace.ts
/// <reference types="node" />

import * as anchor from "@coral-xyz/anchor";
import { BN, Program } from "@coral-xyz/anchor";
import {
  Keypair,
  LAMPORTS_PER_SOL,
  PublicKey,
  SystemProgram,
  SYSVAR_RENT_PUBKEY,
  Transaction,
  sendAndConfirmTransaction,
} from "@solana/web3.js";

// Use a runtime require so TypeScript doesn't error when the module isn't installed yet.
// You'll get a clear runtime error if it's missing when you actually run the test.
declare var require: any;
const spl = (() => {
  try {
    return require("@solana/spl-token");
  } catch (e) {
    throw new Error(
      "Missing dependency '@solana/spl-token'. Install it with:\n  npm i @solana/spl-token"
    );
  }
})();

// Pull what we need from spl-token at runtime
const {
  ASSOCIATED_TOKEN_PROGRAM_ID,
  TOKEN_PROGRAM_ID,
  createMint,
  getAssociatedTokenAddressSync,
  getOrCreateAssociatedTokenAccount,
  mintTo,
  createTransferInstruction,
  getAccount,
} = spl;

describe("marketplace", () => {
  const provider = anchor.AnchorProvider.env();
  anchor.setProvider(provider);

  // Use Program<any> to avoid type instantiation depth errors.
  const program = anchor.workspace.BrandNftMarketplace as Program<any>;
  const wallet = provider.wallet as anchor.Wallet;

  // Shorthands to avoid deep generics (helps with TS 2589)
  const M = program.methods as any;
  const A = program.account as any;

  // ── PDAs ───────────────────────────────────────────────────────────────
  let marketplacePda: PublicKey;
  let vaultPda: PublicKey;

  // ── Shared accounts ───────────────────────────────────────────────────
  const treasury = Keypair.generate(); // writable payout wallet (never signs in ix)
  let nftMint: PublicKey;
  let ownerNftAta: PublicKey;

  // ── Listing bundle (prepare_list_nft_a + prepare_list_nft_b + list_nft) ─
  const listedNft = Keypair.generate();
  const escrowToken = Keypair.generate();          // created in prepare_list_nft_a
  const fractionMint = Keypair.generate();         // created in prepare_list_nft_a
  let ownerFractionAta: PublicKey;                 // created in prepare_list_nft_b (ATA owner = wallet)
  let fractionTreasuryAta: PublicKey;              // created in prepare_list_nft_b (ATA owner = PDA)

  // ── Math helpers using BN (mirrors on-chain) ───────────────────────────
  const quoteBuyBN = (p0: BN, a: BN, s: BN) => {
    // total = p0*a + p0*a^2/(2*s)
    const p0a = p0.mul(a);
    const a2 = a.mul(a);
    const term = p0.mul(a2).div(new BN(2)).div(s);
    const total = p0a.add(term);
    const next = p0.add(p0.mul(a).div(s));
    return { total, next };
  };
  const quoteSellBN = (p0: BN, a: BN, s: BN) => {
    // total = p0*a - p0*a^2/(2*s)
    const p0a = p0.mul(a);
    const a2 = a.mul(a);
    const term = p0.mul(a2).div(new BN(2)).div(s);
    const total = p0a.sub(term);
    const next = p0.sub(p0.mul(a).div(s));
    return { total, next };
  };
  const nftPriceFromFracBN = (p: BN, s: BN) => p.mul(s).mul(new BN(105)).div(new BN(100));

  const airdrop = async (pubkey: PublicKey, sol = 10) => {
    const sig = await provider.connection.requestAirdrop(pubkey, sol * LAMPORTS_PER_SOL);
    await provider.connection.confirmTransaction(sig, "confirmed");
  };

  it("Initializes marketplace + vault PDAs; mints a 1/1 SPL NFT to owner", async function () {
    this.timeout(120_000);

    [marketplacePda] = PublicKey.findProgramAddressSync(
      [Buffer.from("marketplace")],
      program.programId
    );
    [vaultPda] = PublicKey.findProgramAddressSync(
      [Buffer.from("vault")],
      program.programId
    );

    await airdrop(wallet.publicKey, 20);
    await airdrop(treasury.publicKey, 1);

    // initialize_marketplace
    await M.initializeMarketplace()
      .accounts({
        authority: wallet.publicKey,
        marketplace: marketplacePda,
        treasury: treasury.publicKey,
        vault: vaultPda,
        systemProgram: SystemProgram.programId,
      })
      .rpc();

    // Create a 0-decimals SPL mint and mint 1 to the owner as our “NFT”
    nftMint = await createMint(
      provider.connection,
      wallet.payer,
      wallet.publicKey, // mint authority
      wallet.publicKey, // freeze authority
      0
    );
    ownerNftAta = getAssociatedTokenAddressSync(nftMint, wallet.publicKey);
    await getOrCreateAssociatedTokenAccount(
      provider.connection,
      wallet.payer,
      nftMint,
      wallet.publicKey
    );
    await mintTo(
      provider.connection,
      wallet.payer,
      nftMint,
      ownerNftAta,
      wallet.publicKey,
      1
    );

    const ownerNftAcc = await getAccount(provider.connection, ownerNftAta);
    if (Number(ownerNftAcc.amount) !== 1) throw new Error("Owner NFT mint failed");
  });

  it("prepare_list_nft_a creates escrow token account & fraction mint", async () => {
    await M.prepareListNftA()
      .accounts({
        owner: wallet.publicKey,
        marketplace: marketplacePda,
        nftMint,
        escrowAccount: escrowToken.publicKey,  // init
        fractionMint: fractionMint.publicKey,  // init
        tokenProgram: TOKEN_PROGRAM_ID,
        systemProgram: SystemProgram.programId,
        rent: SYSVAR_RENT_PUBKEY,
      })
      .signers([escrowToken, fractionMint])
      .rpc();
  });

  it("prepare_list_nft_b creates owner & treasury fraction ATAs", async () => {
    // Pre-compute the addresses we expect
    ownerFractionAta = getAssociatedTokenAddressSync(fractionMint.publicKey, wallet.publicKey);
    fractionTreasuryAta = getAssociatedTokenAddressSync(
      fractionMint.publicKey,
      marketplacePda,
      true // allowOwnerOffCurve for PDA
    );

    await M.prepareListNftB()
      .accounts({
        owner: wallet.publicKey,
        marketplace: marketplacePda,
        fractionMint: fractionMint.publicKey,
        ownerFractionAccount: ownerFractionAta,      // init ATA
        fractionTreasury: fractionTreasuryAta,       // init ATA
        tokenProgram: TOKEN_PROGRAM_ID,
        associatedTokenProgram: ASSOCIATED_TOKEN_PROGRAM_ID,
        systemProgram: SystemProgram.programId,
      })
      .rpc();

    // Sanity: both ATAs should exist with 0 balance initially
    const o = await getAccount(provider.connection, ownerFractionAta);
    const t = await getAccount(provider.connection, fractionTreasuryAta);
    if (Number(o.amount) !== 0 || Number(t.amount) !== 0) {
      throw new Error("ATAs from prepare_list_nft_b should start at 0 balance");
    }
  });

  it("list_nft escrows the NFT and mints fractions (owner 100%, community 0%, treasury 0%)", async () => {
    const COMMUNITY = 0; // %
    const FRACTION_SUPPLY = new BN(1_000);
    const INITIAL_PRICE = new BN(1_000_000); // lamports per fraction (0.001 SOL)

    // Reuse ownerFractionAta as community_reward_account since COMMUNITY=0 (no-op).
    await M.listNft(INITIAL_PRICE, FRACTION_SUPPLY, COMMUNITY)
      .accounts({
        owner: wallet.publicKey,
        listedNft: listedNft.publicKey,   // init
        nftMint,
        ownerNftAccount: ownerNftAta,
        escrowAccount: escrowToken.publicKey,
        fractionMint: fractionMint.publicKey,
        ownerFractionAccount: ownerFractionAta,
        fractionTreasury: fractionTreasuryAta,
        communityRewardAccount: ownerFractionAta,
        marketplace: marketplacePda,
        // optional nft_metadata omitted
        tokenProgram: TOKEN_PROGRAM_ID,
        associatedTokenProgram: ASSOCIATED_TOKEN_PROGRAM_ID,
        systemProgram: SystemProgram.programId,
        rent: SYSVAR_RENT_PUBKEY,
      })
      .signers([listedNft])
      .rpc();

    // Post-conditions
    const listing = await A["listedNft"].fetch(listedNft.publicKey);
    if (!listing) throw new Error("Missing ListedNFT account");

    const ownerFracAcc = await getAccount(provider.connection, ownerFractionAta);
    const treasFracAcc = await getAccount(provider.connection, fractionTreasuryAta);

    if (Number(ownerFracAcc.amount) !== 1_000) {
      throw new Error("Owner fraction balance not minted correctly");
    }
    if (Number(treasFracAcc.amount) !== 0) {
      throw new Error("Treasury fraction balance should be zero at listing");
    }
  });

  it("Seeds treasury inventory with some fractions so buys can succeed", async () => {
    // Move 200 fractions owner → treasury
    const tx = new Transaction().add(
      createTransferInstruction(
        ownerFractionAta,
        fractionTreasuryAta,
        wallet.publicKey,
        200,
        [],
        TOKEN_PROGRAM_ID
      )
    );
    await sendAndConfirmTransaction(provider.connection, tx, [wallet.payer]);

    const treas = await getAccount(provider.connection, fractionTreasuryAta);
    if (Number(treas.amount) !== 200) throw new Error("Treasury inventory not seeded");
  });

  it("Buyer purchases and then sells fractions (bonding curve updates price)", async () => {
    const listingBefore = await A["listedNft"].fetch(listedNft.publicKey);
    const p0 = new BN(listingBefore.currentPrice);
    const s = new BN(listingBefore.fractionSupply.toString());

    // Fresh buyer
    const buyer = Keypair.generate();
    await airdrop(buyer.publicKey, 10);

    const buyerFracAta = getAssociatedTokenAddressSync(
      fractionMint.publicKey,
      buyer.publicKey
    );
    await getOrCreateAssociatedTokenAccount(
      provider.connection,
      wallet.payer,
      fractionMint.publicKey,
      buyer.publicKey
    );

    // BUY 50 fractions
    const buyAmount = new BN(50);
    await M.buyFraction(buyAmount)
      .accounts({
        buyer: buyer.publicKey,
        listedNft: listedNft.publicKey,
        fractionTreasury: fractionTreasuryAta,
        buyerFractionAccount: buyerFracAta,
        marketplace: marketplacePda,
        vault: vaultPda,
        tokenProgram: TOKEN_PROGRAM_ID,
        systemProgram: SystemProgram.programId,
      })
      .signers([buyer])
      .rpc();

    let afterBuy = await A["listedNft"].fetch(listedNft.publicKey);
    const expectedAfterBuy = quoteBuyBN(p0, buyAmount, s).next;
    if (!new BN(afterBuy.currentPrice).eq(expectedAfterBuy)) {
      throw new Error(
        `Post-buy price mismatch: on-chain=${afterBuy.currentPrice} expected=${expectedAfterBuy.toString()}`
      );
    }

    // SELL 20 fractions
    const sellAmount = new BN(20);
    await M.sellFraction(sellAmount)
      .accounts({
        seller: buyer.publicKey,
        listedNft: listedNft.publicKey,
        sellerFractionAccount: buyerFracAta,
        fractionTreasury: fractionTreasuryAta,
        marketplace: marketplacePda,
        vault: vaultPda,
        tokenProgram: TOKEN_PROGRAM_ID,
        systemProgram: SystemProgram.programId,
      })
      .signers([buyer])
      .rpc();

    const afterSell = await A["listedNft"].fetch(listedNft.publicKey);
    const expectedAfterSell = quoteSellBN(expectedAfterBuy, sellAmount, s).next;
    if (!new BN(afterSell.currentPrice).eq(expectedAfterSell)) {
      throw new Error(
        `Post-sell price mismatch: on-chain=${afterSell.currentPrice} expected=${expectedAfterSell.toString()}`
      );
    }
  });

  it("Buyout transfers escrowed NFT to buyer and flags the listing as sold", async () => {
    const nftBuyer = Keypair.generate();
    await airdrop(nftBuyer.publicKey, 50);

    const buyerNftAta = getAssociatedTokenAddressSync(nftMint, nftBuyer.publicKey);
    await getOrCreateAssociatedTokenAccount(
      provider.connection,
      wallet.payer,
      nftMint,
      nftBuyer.publicKey
    );

    const listing = await A["listedNft"].fetch(listedNft.publicKey);

    await M.buyNft()
      .accounts({
        buyer: nftBuyer.publicKey,
        listedNft: listedNft.publicKey,
        escrowAccount: listing.escrowAccount,
        buyerNftAccount: buyerNftAta,
        marketplace: marketplacePda,
        vault: vaultPda,
        tokenProgram: TOKEN_PROGRAM_ID,
        systemProgram: SystemProgram.programId,
      })
      .signers([nftBuyer])
      .rpc();

    const listingAfter = await A["listedNft"].fetch(listedNft.publicKey);
    if (!listingAfter.sold) throw new Error("Listing should be marked as sold");

    const buyerNftAcc = await getAccount(provider.connection, buyerNftAta);
    if (Number(buyerNftAcc.amount) !== 1) {
      throw new Error("NFT buyout did not transfer token to buyer");
    }

    const expectedBuyout = nftPriceFromFracBN(
      new BN(listingAfter.currentPrice),
      new BN(listingAfter.fractionSupply.toString())
    );
    if (!new BN(listingAfter.salePrice).eq(expectedBuyout)) {
      throw new Error(
        `Buyout price mismatch: on-chain=${listingAfter.salePrice} expected=${expectedBuyout.toString()}`
      );
    }
  });

  it("Holders redeem fractions; treasury sweeps its share", async () => {
    // Owner redeems anything left
    const ownerFrac = await getAccount(provider.connection, ownerFractionAta);
    const ownerBal = new BN(Number(ownerFrac.amount));

    if (ownerBal.gt(new BN(0))) {
      await M.redeemFractions()
        .accounts({
          tokenHolder: wallet.publicKey,
          listedNft: listedNft.publicKey,
          fractionMint: fractionMint.publicKey,
          holderFractionAccount: ownerFractionAta,
          vault: vaultPda,
          tokenProgram: TOKEN_PROGRAM_ID,
          systemProgram: SystemProgram.programId,
        })
        .rpc();

      const ownerAfter = await getAccount(provider.connection, ownerFractionAta);
      if (Number(ownerAfter.amount) !== 0) {
        throw new Error("Owner redemption did not burn fractions");
      }
    }

    // Sweep treasury’s remaining fraction value to `treasury`
    const lamportsBefore = await provider.connection.getBalance(treasury.publicKey);

    await M.sweepTreasuryShare()
      .accounts({
        listedNft: listedNft.publicKey,
        marketplace: marketplacePda,
        treasury: treasury.publicKey,
        fractionTreasury: fractionTreasuryAta,
        fractionMint: fractionMint.publicKey,
        vault: vaultPda,
        tokenProgram: TOKEN_PROGRAM_ID,
        systemProgram: SystemProgram.programId,
      })
      .rpc();

    const treasFracAfter = await getAccount(provider.connection, fractionTreasuryAta);
    if (Number(treasFracAfter.amount) !== 0) {
      throw new Error("Treasury sweep did not burn remaining fractions");
    }

    const lamportsAfter = await provider.connection.getBalance(treasury.publicKey);
    if (lamportsAfter <= lamportsBefore) {
      throw new Error("Treasury did not receive redemption payout");
    }
  });
});