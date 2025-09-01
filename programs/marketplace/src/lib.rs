#![allow(unexpected_cfgs)]

use anchor_lang::prelude::*;
use anchor_spl::associated_token::AssociatedToken;
use anchor_spl::token::{self, Burn, Mint, MintTo, Token, TokenAccount, Transfer};

use mpl_core::{
    instructions::{AddPluginV1CpiBuilder, CreateCollectionV2CpiBuilder, CreateV2CpiBuilder},
    types::{Creator as CoreCreator, Plugin, PluginAuthority, RuleSet, Royalties},
    ID as MPL_CORE_ID,
};

use std::convert::TryFrom;

declare_id!("26ztYB7NYJ8fz2kbnXxmTyn5ThYDcW6aa64bB2LtpGhb");

const MARKETPLACE_SEED: &[u8] = b"marketplace";
const NFT_METADATA_SEED: &[u8] = b"nft_metadata";
const COLLECTION_INFO_SEED: &[u8] = b"collection_info";
const VAULT_SEED: &[u8] = b"vault";

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct CreatorInput {
    pub address: Pubkey,
    pub percentage: u8,
    pub verified: bool,
}

impl From<&CreatorInput> for CoreCreator {
    fn from(c: &CreatorInput) -> Self {
        Self {
            address: c.address,
            percentage: c.percentage,
        }
    }
}

#[program]
pub mod brand_nft_marketplace {
    use super::*;

    pub fn initialize_marketplace(ctx: Context<InitializeMarketplace>) -> Result<()> {
        let marketplace = &mut ctx.accounts.marketplace;
        marketplace.authority = ctx.accounts.authority.key();
        marketplace.treasury = ctx.accounts.treasury.key();
        marketplace.nft_count = 0;
        marketplace.collection_count = 0;
        Ok(())
    }

    pub fn create_collection(ctx: Context<CreateCollection>, name: String, uri: String) -> Result<()> {
        require!(name.len() <= 32, ErrorCode::NameTooLong);
        require!(uri.len() <= 200, ErrorCode::UriTooLong);

        CreateCollectionV2CpiBuilder::new(&ctx.accounts.mpl_core_program)
            .collection(&ctx.accounts.collection)
            .update_authority(Some(&ctx.accounts.update_authority))
            .payer(&ctx.accounts.payer)
            .system_program(&ctx.accounts.system_program.to_account_info())
            .name(name.clone())
            .uri(uri.clone())
            .invoke()?; 

        let info = &mut ctx.accounts.collection_info;
        info.collection = ctx.accounts.collection.key();
        info.authority = ctx.accounts.update_authority.key();
        info.name = name;
        info.uri = uri;
        info.created_at = Clock::get()?.unix_timestamp;

        let marketplace = &mut ctx.accounts.marketplace;
        marketplace.collection_count = marketplace
            .collection_count
            .checked_add(1)
            .ok_or(ErrorCode::ArithmeticOverflow)?;

        emit!(CollectionCreated {
            collection: ctx.accounts.collection.key(),
            authority: ctx.accounts.update_authority.key(),
            name: info.name.clone(),
        });

        Ok(())
    }

    /// Step A: create escrow (NFT TokenAccount) and the fraction mint.
    pub fn prepare_list_nft_a(_ctx: Context<PrepareListNFTA>) -> Result<()> {
        Ok(())
    }

    /// Step B: create ATAs for owner and marketplace (fraction treasury).
    pub fn prepare_list_nft_b(_ctx: Context<PrepareListNFTB>) -> Result<()> {
        Ok(())
    }

    /// Mint a Core asset AND register program metadata keyed by SPL `nft_mint`.
    pub fn mint_nft(ctx: Context<MintNFT>, name: String, uri: String) -> Result<()> {
        require!(name.len() <= 32, ErrorCode::NameTooLong);
        require!(uri.len() <= 200, ErrorCode::UriTooLong);

        CreateV2CpiBuilder::new(&ctx.accounts.mpl_core_program)
            .asset(&ctx.accounts.asset)
            .collection(Some(&ctx.accounts.collection))
            .payer(&ctx.accounts.payer)
            .owner(Some(&ctx.accounts.owner))
            .update_authority(Some(&ctx.accounts.update_authority))
            .system_program(&ctx.accounts.system_program.to_account_info())
            .name(name.clone())
            .uri(uri.clone())
            .invoke()?; 


        let meta = &mut ctx.accounts.nft_metadata;
        meta.asset = ctx.accounts.nft_mint.key(); 
        meta.core_asset = ctx.accounts.asset.key(); 
        meta.collection = ctx.accounts.collection.key();
        meta.owner = ctx.accounts.owner.key();
        meta.name = name;
        meta.uri = uri;
        meta.created_at = Clock::get()?.unix_timestamp;
        meta.has_royalties = false;
        meta.royalty_basis_points = 0;

        ctx.accounts.marketplace.nft_count = ctx
            .accounts
            .marketplace
            .nft_count
            .checked_add(1)
            .ok_or(ErrorCode::ArithmeticOverflow)?;

        emit!(NFTMinted {
            asset: ctx.accounts.asset.key(),
            collection: ctx.accounts.collection.key(),
            owner: ctx.accounts.owner.key(),
            name: meta.name.clone(),
        });

        Ok(())
    }

    pub fn set_royalties(
        ctx: Context<SetRoyalties>,
        basis_points: u16,
        creators_input: Vec<CreatorInput>,
    ) -> Result<()> {
        require!(basis_points <= 10_000, ErrorCode::InvalidRoyaltyBasisPoints);
        require!(!creators_input.is_empty(), ErrorCode::NoCreators);

        let total_percentage: u16 = creators_input.iter().map(|c| c.percentage as u16).sum();
        require!(total_percentage == 100, ErrorCode::InvalidCreatorPercentages);

        require!(
            ctx.accounts.nft_metadata.core_asset == ctx.accounts.asset.key(),
            ErrorCode::InvalidMetaplexAsset
        );

        // Convert creators to mpl_core types
        let creators: Vec<CoreCreator> = creators_input.iter().map(CoreCreator::from).collect();

        let royalties_plugin = Royalties {
            basis_points,
            creators,
            rule_set: RuleSet::None,
        };

        AddPluginV1CpiBuilder::new(&ctx.accounts.mpl_core_program)
            .asset(&ctx.accounts.asset)
            .payer(&ctx.accounts.payer)
            .authority(Some(&ctx.accounts.update_authority))
            .system_program(&ctx.accounts.system_program.to_account_info())
            .plugin(Plugin::Royalties(royalties_plugin))
            .init_authority(PluginAuthority::UpdateAuthority)
            .invoke()?; 

        let meta = &mut ctx.accounts.nft_metadata;
        meta.has_royalties = true;
        meta.royalty_basis_points = basis_points;

        emit!(RoyaltiesSet {
            asset: ctx.accounts.asset.key(),
            basis_points,
            creators_count: creators_input.len() as u8,
        });

        Ok(())
    }

    pub fn list_nft(
        ctx: Context<ListNFT>,
        initial_price: u64,
        fraction_supply: u64,
        community_reward_percentage: u8,
    ) -> Result<()> {
        require!(community_reward_percentage <= 100, ErrorCode::InvalidPercentage);
        require!(fraction_supply > 0, ErrorCode::InvalidSupply);
        require!(initial_price > 0, ErrorCode::InvalidPrice);

        let listed = &mut ctx.accounts.listed_nft;
        listed.owner = ctx.accounts.owner.key();
        listed.nft_mint = ctx.accounts.nft_mint.key();
        listed.fraction_mint = ctx.accounts.fraction_mint.key();
        listed.escrow_account = ctx.accounts.escrow_account.key();
        listed.initial_price = initial_price;
        listed.current_price = initial_price;
        listed.fraction_supply = fraction_supply;
        listed.community_reward_percentage = community_reward_percentage;
        listed.is_metaplex_asset = ctx.accounts.nft_metadata.is_some();
        listed.sale_price = 0;
        listed.sold = false;

        // Move NFT into escrow (authority = owner)
        token::transfer(
            CpiContext::new(
                ctx.accounts.token_program.to_account_info(),
                Transfer {
                    from: ctx.accounts.owner_nft_account.to_account_info(),
                    to: ctx.accounts.escrow_account.to_account_info(),
                    authority: ctx.accounts.owner.to_account_info(),
                },
            ),
            1,
        )?;

        // PDA signer for SPL mint/transfers
        let mp_seeds: &[&[u8]] = &[MARKETPLACE_SEED, &[ctx.bumps.marketplace]];
        let mp_signer: &[&[&[u8]]] = &[&mp_seeds];

        // Fractions split
        let owner_percent = 100u64
            .checked_sub(community_reward_percentage as u64)
            .ok_or(ErrorCode::ArithmeticOverflow)?;
        let owner_amount = fraction_supply
            .checked_mul(owner_percent)
            .ok_or(ErrorCode::ArithmeticOverflow)?
            .checked_div(100)
            .ok_or(ErrorCode::ArithmeticOverflow)?;
        let community_amount = fraction_supply
            .checked_mul(community_reward_percentage as u64)
            .ok_or(ErrorCode::ArithmeticOverflow)?
            .checked_div(100)
            .ok_or(ErrorCode::ArithmeticOverflow)?;
        let treasury_amount = fraction_supply
            .checked_sub(owner_amount)
            .ok_or(ErrorCode::ArithmeticOverflow)?
            .checked_sub(community_amount)
            .ok_or(ErrorCode::ArithmeticOverflow)?;

        // owner share
        token::mint_to(
            CpiContext::new_with_signer(
                ctx.accounts.token_program.to_account_info(),
                MintTo {
                    mint: ctx.accounts.fraction_mint.to_account_info(),
                    to: ctx.accounts.owner_fraction_account.to_account_info(),
                    authority: ctx.accounts.marketplace.to_account_info(),
                },
                mp_signer,
            ),
            owner_amount,
        )?;

        // community share
        token::mint_to(
            CpiContext::new_with_signer(
                ctx.accounts.token_program.to_account_info(),
                MintTo {
                    mint: ctx.accounts.fraction_mint.to_account_info(),
                    to: ctx.accounts.community_reward_account.to_account_info(),
                    authority: ctx.accounts.marketplace.to_account_info(),
                },
                mp_signer,
            ),
            community_amount,
        )?;

        // treasury inventory
        token::mint_to(
            CpiContext::new_with_signer(
                ctx.accounts.token_program.to_account_info(),
                MintTo {
                    mint: ctx.accounts.fraction_mint.to_account_info(),
                    to: ctx.accounts.fraction_treasury.to_account_info(),
                    authority: ctx.accounts.marketplace.to_account_info(),
                },
                mp_signer,
            ),
            treasury_amount,
        )?;

        emit!(NFTListed {
            nft_mint: ctx.accounts.nft_mint.key(),
            owner: ctx.accounts.owner.key(),
            initial_price,
            fraction_supply,
            community_reward_percentage,
        });

        Ok(())
    }

    pub fn buy_fraction(ctx: Context<BuyFraction>, amount: u64) -> Result<()> {
        require!(amount > 0, ErrorCode::InvalidAmount);
        let listed = &mut ctx.accounts.listed_nft;
        require!(!listed.sold, ErrorCode::TradingClosed);
        require!(
            ctx.accounts.fraction_treasury.amount >= amount,
            ErrorCode::InsufficientTreasuryTokens
        );

        let (total_cost, next_price) =
            quote_buy(listed.current_price, amount, listed.fraction_supply)?;

        // Buyer -> VAULT (lamports)
        anchor_lang::system_program::transfer(
            CpiContext::new(
                ctx.accounts.system_program.to_account_info(),
                anchor_lang::system_program::Transfer {
                    from: ctx.accounts.buyer.to_account_info(),
                    to: ctx.accounts.vault.to_account_info(),
                },
            ),
            total_cost,
        )?;

        // Treasury -> buyer (fractions), authority = marketplace PDA
        let mp_seeds: &[&[u8]] = &[MARKETPLACE_SEED, &[ctx.bumps.marketplace]];
        let mp_signer: &[&[&[u8]]] = &[&mp_seeds];
        token::transfer(
            CpiContext::new_with_signer(
                ctx.accounts.token_program.to_account_info(),
                Transfer {
                    from: ctx.accounts.fraction_treasury.to_account_info(),
                    to: ctx.accounts.buyer_fraction_account.to_account_info(),
                    authority: ctx.accounts.marketplace.to_account_info(),
                },
                mp_signer,
            ),
            amount,
        )?;

        listed.current_price = next_price;

        let nft_price = calculate_nft_price(next_price, listed.fraction_supply)?;
        emit!(PriceUpdated {
            nft_mint: listed.nft_mint,
            new_fraction_price: next_price,
            new_nft_price: nft_price,
        });

        Ok(())
    }

    pub fn sell_fraction(ctx: Context<SellFraction>, amount: u64) -> Result<()> {
        require!(amount > 0, ErrorCode::InvalidAmount);
        let listed = &mut ctx.accounts.listed_nft;
        require!(!listed.sold, ErrorCode::TradingClosed);

        let (total_proceeds, next_price) =
            quote_sell(listed.current_price, amount, listed.fraction_supply)?;

        // Seller -> treasury (fractions)
        token::transfer(
            CpiContext::new(
                ctx.accounts.token_program.to_account_info(),
                Transfer {
                    from: ctx.accounts.seller_fraction_account.to_account_info(),
                    to: ctx.accounts.fraction_treasury.to_account_info(),
                    authority: ctx.accounts.seller.to_account_info(),
                },
            ),
            amount,
        )?;

        // VAULT -> seller (lamports), signer = VAULT PDA
        let v_seeds: &[&[u8]] = &[VAULT_SEED, &[ctx.bumps.vault]];
        let v_signer: &[&[&[u8]]] = &[&v_seeds];
        anchor_lang::system_program::transfer(
            CpiContext::new_with_signer(
                ctx.accounts.system_program.to_account_info(),
                anchor_lang::system_program::Transfer {
                    from: ctx.accounts.vault.to_account_info(),
                    to: ctx.accounts.seller.to_account_info(),
                },
                v_signer,
            ),
            total_proceeds,
        )?;

        listed.current_price = next_price;

        let nft_price = calculate_nft_price(next_price, listed.fraction_supply)?;
        emit!(PriceUpdated {
            nft_mint: listed.nft_mint,
            new_fraction_price: next_price,
            new_nft_price: nft_price,
        });

        Ok(())
    }

    pub fn buy_nft(ctx: Context<BuyNFT>) -> Result<()> {
        let listed = &mut ctx.accounts.listed_nft;
        require!(!listed.sold, ErrorCode::NFTAlreadySold);

        let buyout_price = calculate_nft_price(listed.current_price, listed.fraction_supply)?;

        // Buyer -> VAULT (lamports)
        anchor_lang::system_program::transfer(
            CpiContext::new(
                ctx.accounts.system_program.to_account_info(),
                anchor_lang::system_program::Transfer {
                    from: ctx.accounts.buyer.to_account_info(),
                    to: ctx.accounts.vault.to_account_info(),
                },
            ),
            buyout_price,
        )?;

        // Escrow -> buyer (NFT), signer = marketplace PDA
        let mp_seeds: &[&[u8]] = &[MARKETPLACE_SEED, &[ctx.bumps.marketplace]];
        let mp_signer: &[&[&[u8]]] = &[&mp_seeds];
        token::transfer(
            CpiContext::new_with_signer(
                ctx.accounts.token_program.to_account_info(),
                Transfer {
                    from: ctx.accounts.escrow_account.to_account_info(),
                    to: ctx.accounts.buyer_nft_account.to_account_info(),
                    authority: ctx.accounts.marketplace.to_account_info(),
                },
                mp_signer,
            ),
            1,
        )?;

        listed.owner = ctx.accounts.buyer.key();
        listed.sold = true;
        listed.sale_price = buyout_price;

        emit!(NFTSold {
            nft_mint: listed.nft_mint,
            new_owner: ctx.accounts.buyer.key(),
            sale_price: buyout_price,
        });

        Ok(())
    }

    pub fn redeem_fractions(ctx: Context<RedeemFractions>) -> Result<()> {
        let listed = &ctx.accounts.listed_nft;
        require!(listed.sold, ErrorCode::NFTNotSoldYet);

        let bal = ctx.accounts.holder_fraction_account.amount;
        let redemption_value = (listed.sale_price as u128)
            .checked_mul(bal as u128)
            .ok_or(ErrorCode::ArithmeticOverflow)?
            .checked_div(listed.fraction_supply as u128)
            .ok_or(ErrorCode::ArithmeticOverflow)? as u64;

        // Burn fractions
        token::burn(
            CpiContext::new(
                ctx.accounts.token_program.to_account_info(),
                Burn {
                    mint: ctx.accounts.fraction_mint.to_account_info(),
                    from: ctx.accounts.holder_fraction_account.to_account_info(),
                    authority: ctx.accounts.token_holder.to_account_info(),
                },
            ),
            bal,
        )?;

        // VAULT -> holder (lamports), signer = VAULT PDA
        let v_seeds: &[&[u8]] = &[VAULT_SEED, &[ctx.bumps.vault]];
        let v_signer: &[&[&[u8]]] = &[&v_seeds];
        anchor_lang::system_program::transfer(
            CpiContext::new_with_signer(
                ctx.accounts.system_program.to_account_info(),
                anchor_lang::system_program::Transfer {
                    from: ctx.accounts.vault.to_account_info(),
                    to: ctx.accounts.token_holder.to_account_info(),
                },
                v_signer,
            ),
            redemption_value,
        )?;

        Ok(())
    }

    /// Burn treasury-held fractions and pay their share to the configured treasury wallet.
    pub fn sweep_treasury_share(ctx: Context<SweepTreasuryShare>) -> Result<()> {
        let listed = &ctx.accounts.listed_nft;
        require!(listed.sold, ErrorCode::NFTNotSoldYet);

        let bal = ctx.accounts.fraction_treasury.amount;
        if bal == 0 {
            return Ok(());
        }

        let redemption_value = (listed.sale_price as u128)
            .checked_mul(bal as u128)
            .ok_or(ErrorCode::ArithmeticOverflow)?
            .checked_div(listed.fraction_supply as u128)
            .ok_or(ErrorCode::ArithmeticOverflow)? as u64;

        // Burn treasury fractions (authority = marketplace PDA)
        let mp_seeds: &[&[u8]] = &[MARKETPLACE_SEED, &[ctx.bumps.marketplace]];
        let mp_signer: &[&[&[u8]]] = &[&mp_seeds];
        token::burn(
            CpiContext::new_with_signer(
                ctx.accounts.token_program.to_account_info(),
                Burn {
                    mint: ctx.accounts.fraction_mint.to_account_info(),
                    from: ctx.accounts.fraction_treasury.to_account_info(),
                    authority: ctx.accounts.marketplace.to_account_info(),
                },
                mp_signer,
            ),
            bal,
        )?;

        // VAULT -> treasury (lamports), signer = VAULT PDA
        let v_seeds: &[&[u8]] = &[VAULT_SEED, &[ctx.bumps.vault]];
        let v_signer: &[&[&[u8]]] = &[&v_seeds];
        anchor_lang::system_program::transfer(
            CpiContext::new_with_signer(
                ctx.accounts.system_program.to_account_info(),
                anchor_lang::system_program::Transfer {
                    from: ctx.accounts.vault.to_account_info(),
                    to: ctx.accounts.treasury.to_account_info(),
                },
                v_signer,
            ),
            redemption_value,
        )?;

        Ok(())
    }
}

// ================= Accounts =================

#[derive(Accounts)]
pub struct InitializeMarketplace<'info> {
    #[account(mut)]
    pub authority: Signer<'info>,

    #[account(
        init,
        payer = authority,
        space = 8 + 32 + 32 + 8 + 8,
        seeds = [MARKETPLACE_SEED],
        bump
    )]
    pub marketplace: Account<'info, Marketplace>,

    /// CHECK: arbitrary treasury wallet
    #[account(mut)]
    pub treasury: AccountInfo<'info>,

    #[account(
        init,
        payer = authority,
        space = 8,
        seeds = [VAULT_SEED],
        bump
    )]
    pub vault: Account<'info, Vault>,

    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct CreateCollection<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,
    /// CHECK: created by mpl-core CPI
    #[account(mut)]
    pub collection: AccountInfo<'info>,
    /// CHECK: must be a signer at runtime
    pub update_authority: AccountInfo<'info>,
    #[account(
        init,
        payer = payer,
        space = 8 + 32 + 32 + (4 + 32) + (4 + 200) + 8,
        seeds = [COLLECTION_INFO_SEED, collection.key().as_ref()],
        bump
    )]
    pub collection_info: Account<'info, CollectionInfo>,
    #[account(mut, seeds = [MARKETPLACE_SEED], bump)]
    pub marketplace: Account<'info, Marketplace>,
    /// CHECK
    #[account(address = MPL_CORE_ID)]
    pub mpl_core_program: AccountInfo<'info>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct PrepareListNFTA<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,

    #[account(seeds = [MARKETPLACE_SEED], bump)]
    pub marketplace: Account<'info, Marketplace>,

    pub nft_mint: Account<'info, Mint>,

    #[account(
        init,
        payer = owner,
        token::mint = nft_mint,
        token::authority = marketplace,
        rent_exempt = enforce
    )]
    pub escrow_account: Account<'info, TokenAccount>,

    #[account(
        init,
        payer = owner,
        mint::decimals = 0,
        mint::authority = marketplace,
        rent_exempt = enforce
    )]
    pub fraction_mint: Account<'info, Mint>,

    pub token_program: Program<'info, Token>,
    pub system_program: Program<'info, System>,
    pub rent: Sysvar<'info, Rent>,
}

#[derive(Accounts)]
pub struct PrepareListNFTB<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,

    #[account(seeds = [MARKETPLACE_SEED], bump)]
    pub marketplace: Account<'info, Marketplace>,

    #[account(mut)]
    pub fraction_mint: Account<'info, Mint>,

    #[account(
        init,
        payer = owner,
        associated_token::mint = fraction_mint,
        associated_token::authority = owner
    )]
    pub owner_fraction_account: Account<'info, TokenAccount>,

    #[account(
        init,
        payer = owner,
        associated_token::mint = fraction_mint,
        associated_token::authority = marketplace
    )]
    pub fraction_treasury: Account<'info, TokenAccount>,

    pub token_program: Program<'info, Token>,
    pub associated_token_program: Program<'info, AssociatedToken>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct MintNFT<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,
    /// CHECK: new owner of Core asset
    pub owner: AccountInfo<'info>,
    /// CHECK: Core asset to be created
    #[account(mut)]
    pub asset: AccountInfo<'info>,
    /// CHECK: Core collection
    #[account(mut)]
    pub collection: AccountInfo<'info>,
    /// signer for collection update authority
    pub update_authority: Signer<'info>,

    #[account(mut)]
    pub nft_mint: Account<'info, Mint>,

    #[account(
        init,
        payer = payer,
        space = 8 + 32 + 32 + 32 + 32 + (4 + 32) + (4 + 200) + 8 + 1 + 2,
        seeds = [NFT_METADATA_SEED, nft_mint.key().as_ref()],
        bump
    )]
    pub nft_metadata: Account<'info, NFTMetadata>,

    #[account(mut, seeds = [MARKETPLACE_SEED], bump)]
    pub marketplace: Account<'info, Marketplace>,

    /// CHECK
    #[account(address = MPL_CORE_ID)]
    pub mpl_core_program: AccountInfo<'info>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct SetRoyalties<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,
    /// CHECK: Core asset to attach royalties plugin
    #[account(mut)]
    pub asset: AccountInfo<'info>,
    pub update_authority: Signer<'info>,

    #[account(mut)]
    pub nft_mint: Account<'info, Mint>,

    #[account(
        mut,
        seeds = [NFT_METADATA_SEED, nft_mint.key().as_ref()],
        bump
    )]
    pub nft_metadata: Account<'info, NFTMetadata>,

    /// CHECK
    #[account(address = MPL_CORE_ID)]
    pub mpl_core_program: AccountInfo<'info>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct ListNFT<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,

    #[account(
        init,
        payer = owner,
        space = 8 + 32 + 32 + 32 + 32 + 8 + 8 + 8 + 1 + 1 + 8 + 1
    )]
    pub listed_nft: Account<'info, ListedNFT>,

    pub nft_mint: Account<'info, Mint>,

    #[account(
        mut,
        constraint = owner_nft_account.mint == nft_mint.key(),
        constraint = owner_nft_account.owner == owner.key(),
        rent_exempt = enforce
    )]
    pub owner_nft_account: Account<'info, TokenAccount>,

    // PRE-CREATED in PrepareListNFTA
    #[account(
        mut,
        constraint = escrow_account.mint == nft_mint.key(),
        constraint = escrow_account.owner == marketplace.key()
    )]
    pub escrow_account: Account<'info, TokenAccount>,

    // PRE-CREATED in PrepareListNFTA
    #[account(mut)]
    pub fraction_mint: Account<'info, Mint>,

    // PRE-CREATED in PrepareListNFTB
    #[account(
        mut,
        constraint = owner_fraction_account.mint == fraction_mint.key(),
        constraint = owner_fraction_account.owner == owner.key()
    )]
    pub owner_fraction_account: Account<'info, TokenAccount>,

    // PRE-CREATED in PrepareListNFTB
    #[account(
        mut,
        constraint = fraction_treasury.mint == fraction_mint.key(),
        constraint = fraction_treasury.owner == marketplace.key()
    )]
    pub fraction_treasury: Account<'info, TokenAccount>,

    // Provided by caller; must be same mint, can be any authority
    #[account(
        mut,
        constraint = community_reward_account.mint == fraction_mint.key(),
        rent_exempt = enforce
    )]
    pub community_reward_account: Account<'info, TokenAccount>,

    #[account(seeds = [MARKETPLACE_SEED], bump)]
    pub marketplace: Account<'info, Marketplace>,

    #[account(
        seeds = [NFT_METADATA_SEED, nft_mint.key().as_ref()],
        bump
    )]
    pub nft_metadata: Option<Account<'info, NFTMetadata>>,

    pub token_program: Program<'info, Token>,
    pub associated_token_program: Program<'info, AssociatedToken>,
    pub system_program: Program<'info, System>,
    pub rent: Sysvar<'info, Rent>,
}

#[derive(Accounts)]
pub struct BuyFraction<'info> {
    #[account(mut)]
    pub buyer: Signer<'info>,
    #[account(mut)]
    pub listed_nft: Account<'info, ListedNFT>,
    #[account(mut, constraint = fraction_treasury.mint == listed_nft.fraction_mint)]
    pub fraction_treasury: Account<'info, TokenAccount>,
    #[account(mut, constraint = buyer_fraction_account.mint == listed_nft.fraction_mint)]
    pub buyer_fraction_account: Account<'info, TokenAccount>,
    #[account(seeds = [MARKETPLACE_SEED], bump)]
    pub marketplace: Account<'info, Marketplace>,

    #[account(mut, seeds = [VAULT_SEED], bump)]
    pub vault: Account<'info, Vault>,

    pub token_program: Program<'info, Token>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct SellFraction<'info> {
    #[account(mut)]
    pub seller: Signer<'info>,
    #[account(mut)]
    pub listed_nft: Account<'info, ListedNFT>,
    #[account(
        mut,
        constraint = seller_fraction_account.mint == listed_nft.fraction_mint,
        constraint = seller_fraction_account.owner == seller.key()
    )]
    pub seller_fraction_account: Account<'info, TokenAccount>,
    #[account(mut, constraint = fraction_treasury.mint == listed_nft.fraction_mint)]
    pub fraction_treasury: Account<'info, TokenAccount>,
    #[account(mut, seeds = [MARKETPLACE_SEED], bump)]
    pub marketplace: Account<'info, Marketplace>,

    #[account(mut, seeds = [VAULT_SEED], bump)]
    pub vault: Account<'info, Vault>,

    pub token_program: Program<'info, Token>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct BuyNFT<'info> {
    #[account(mut)]
    pub buyer: Signer<'info>,
    #[account(mut)]
    pub listed_nft: Account<'info, ListedNFT>,
    #[account(
        mut,
        constraint = escrow_account.mint == listed_nft.nft_mint,
        constraint = escrow_account.owner == marketplace.key()
    )]
    pub escrow_account: Account<'info, TokenAccount>,
    #[account(
        mut,
        constraint = buyer_nft_account.mint == listed_nft.nft_mint,
        constraint = buyer_nft_account.owner == buyer.key()
    )]
    pub buyer_nft_account: Account<'info, TokenAccount>,
    #[account(mut, seeds = [MARKETPLACE_SEED], bump)]
    pub marketplace: Account<'info, Marketplace>,

    #[account(mut, seeds = [VAULT_SEED], bump)]
    pub vault: Account<'info, Vault>,

    pub token_program: Program<'info, Token>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct RedeemFractions<'info> {
    #[account(mut)]
    pub token_holder: Signer<'info>,
    #[account(mut)]
    pub listed_nft: Account<'info, ListedNFT>,
    #[account(mut, constraint = fraction_mint.key() == listed_nft.fraction_mint)]
    pub fraction_mint: Account<'info, Mint>,
    #[account(
        mut,
        constraint = holder_fraction_account.mint == listed_nft.fraction_mint,
        constraint = holder_fraction_account.owner == token_holder.key()
    )]
    pub holder_fraction_account: Account<'info, TokenAccount>,
    #[account(mut, seeds = [VAULT_SEED], bump)]
    pub vault: Account<'info, Vault>,

    pub token_program: Program<'info, Token>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct SweepTreasuryShare<'info> {
    #[account(mut)]
    pub listed_nft: Account<'info, ListedNFT>,

    #[account(
        mut,
        seeds = [MARKETPLACE_SEED],
        bump,
        constraint = marketplace.treasury == treasury.key()
    )]
    pub marketplace: Account<'info, Marketplace>,

    /// CHECK: paid via constraint; receives lamports
    #[account(mut)]
    pub treasury: AccountInfo<'info>,

    #[account(
        mut,
        constraint = fraction_treasury.mint == listed_nft.fraction_mint,
        constraint = fraction_treasury.owner == marketplace.key()
    )]
    pub fraction_treasury: Account<'info, TokenAccount>,

    #[account(mut, constraint = fraction_mint.key() == listed_nft.fraction_mint)]
    pub fraction_mint: Account<'info, Mint>,

    #[account(mut, seeds = [VAULT_SEED], bump)]
    pub vault: Account<'info, Vault>,

    pub token_program: Program<'info, Token>,
    pub system_program: Program<'info, System>,
}

// ================= State =================

#[account]
pub struct Marketplace {
    pub authority: Pubkey,
    pub treasury: Pubkey,
    pub nft_count: u64,
    pub collection_count: u64,
}

#[account]
pub struct Vault {} // zero-data lamport vault PDA

#[account]
pub struct CollectionInfo {
    pub collection: Pubkey,
    pub authority: Pubkey,
    pub name: String, // <=32
    pub uri: String,  // <=200
    pub created_at: i64,
}

#[account]
pub struct NFTMetadata {
    pub asset: Pubkey,      // SPL mint (key for our PDA)
    pub core_asset: Pubkey, // Core asset key
    pub collection: Pubkey, // Core collection
    pub owner: Pubkey,
    pub name: String, // <=32
    pub uri: String,  // <=200
    pub created_at: i64,
    pub has_royalties: bool,
    pub royalty_basis_points: u16,
}

#[account]
pub struct ListedNFT {
    pub owner: Pubkey,
    pub nft_mint: Pubkey,
    pub fraction_mint: Pubkey,
    pub escrow_account: Pubkey,
    pub initial_price: u64,   // per fraction
    pub current_price: u64,   // per fraction
    pub fraction_supply: u64, // reference supply
    pub community_reward_percentage: u8,
    pub is_metaplex_asset: bool,
    pub sale_price: u64, // buyout pot
    pub sold: bool,
}

// ================= Errors / Events =================

#[error_code]
pub enum ErrorCode {
    #[msg("Invalid percentage")]
    InvalidPercentage,
    #[msg("Arithmetic overflow")]
    ArithmeticOverflow,
    #[msg("Invalid supply")]
    InvalidSupply,
    #[msg("Invalid price")]
    InvalidPrice,
    #[msg("Invalid amount")]
    InvalidAmount,
    #[msg("Name too long (max 32 characters)")]
    NameTooLong,
    #[msg("URI too long (max 200 characters)")]
    UriTooLong,
    #[msg("Invalid or unexpected metadata/asset")]
    InvalidMetaplexAsset,
    #[msg("Invalid royalty basis points (max 10000)")]
    InvalidRoyaltyBasisPoints,
    #[msg("No creators provided")]
    NoCreators,
    #[msg("Creator percentages must sum to 100")]
    InvalidCreatorPercentages,
    #[msg("Insufficient treasury token balance")]
    InsufficientTreasuryTokens,
    #[msg("NFT already sold")]
    NFTAlreadySold,
    #[msg("NFT not sold yet")]
    NFTNotSoldYet,
    #[msg("Trading is disabled after sale")]
    TradingClosed,
}

#[event]
pub struct NFTListed {
    pub nft_mint: Pubkey,
    pub owner: Pubkey,
    pub initial_price: u64,
    pub fraction_supply: u64,
    pub community_reward_percentage: u8,
}

#[event]
pub struct PriceUpdated {
    pub nft_mint: Pubkey,
    pub new_fraction_price: u64,
    pub new_nft_price: u64,
}

#[event]
pub struct NFTSold {
    pub nft_mint: Pubkey,
    pub new_owner: Pubkey,
    pub sale_price: u64,
}

#[event]
pub struct CollectionCreated {
    pub collection: Pubkey,
    pub authority: Pubkey,
    pub name: String,
}

#[event]
pub struct NFTMinted {
    pub asset: Pubkey,      // Core asset
    pub collection: Pubkey, // Core collection
    pub owner: Pubkey,
    pub name: String,
}

#[event]
pub struct RoyaltiesSet {
    pub asset: Pubkey,
    pub basis_points: u16,
    pub creators_count: u8,
}

// ================= Pricing Helpers =================

fn quote_buy(current_price: u64, amount: u64, total_supply: u64) -> Result<(u64, u64)> {
    require!(total_supply > 0, ErrorCode::InvalidSupply);
    let p0 = current_price as u128;
    let a = amount as u128;
    let s = total_supply as u128;

    let total = p0
        .checked_mul(a)
        .ok_or(ErrorCode::ArithmeticOverflow)?
        .checked_add(
            p0.checked_mul(a.checked_mul(a).ok_or(ErrorCode::ArithmeticOverflow)?)
                .ok_or(ErrorCode::ArithmeticOverflow)?
                .checked_div(2u128)
                .ok_or(ErrorCode::ArithmeticOverflow)?
                .checked_div(s)
                .ok_or(ErrorCode::ArithmeticOverflow)?,
        )
        .ok_or(ErrorCode::ArithmeticOverflow)?;

    let next_price = p0
        .checked_add(
            p0.checked_mul(a)
                .ok_or(ErrorCode::ArithmeticOverflow)?
                .checked_div(s)
                .ok_or(ErrorCode::ArithmeticOverflow)?,
        )
        .ok_or(ErrorCode::ArithmeticOverflow)?;

    Ok((
        u64::try_from(total).map_err(|_| ErrorCode::ArithmeticOverflow)?,
        u64::try_from(next_price).map_err(|_| ErrorCode::ArithmeticOverflow)?,
    ))
}

fn quote_sell(current_price: u64, amount: u64, total_supply: u64) -> Result<(u64, u64)> {
    require!(total_supply > 0, ErrorCode::InvalidSupply);
    let p0 = current_price as u128;
    let a = amount as u128;
    let s = total_supply as u128;

    let total = p0
        .checked_mul(a)
        .ok_or(ErrorCode::ArithmeticOverflow)?
        .checked_sub(
            p0.checked_mul(a.checked_mul(a).ok_or(ErrorCode::ArithmeticOverflow)?)
                .ok_or(ErrorCode::ArithmeticOverflow)?
                .checked_div(2u128)
                .ok_or(ErrorCode::ArithmeticOverflow)?
                .checked_div(s)
                .ok_or(ErrorCode::ArithmeticOverflow)?,
        )
        .ok_or(ErrorCode::ArithmeticOverflow)?;

    let next_price = p0
        .checked_sub(
            p0.checked_mul(a)
                .ok_or(ErrorCode::ArithmeticOverflow)?
                .checked_div(s)
                .ok_or(ErrorCode::ArithmeticOverflow)?,
        )
        .ok_or(ErrorCode::ArithmeticOverflow)?;

    Ok((
        u64::try_from(total).map_err(|_| ErrorCode::ArithmeticOverflow)?,
        u64::try_from(next_price).map_err(|_| ErrorCode::ArithmeticOverflow)?,
    ))
}

fn calculate_nft_price(current_fraction_price: u64, total_supply: u64) -> Result<u64> {
    require!(total_supply > 0, ErrorCode::InvalidSupply);
    (current_fraction_price as u128)
        .checked_mul(total_supply as u128)
        .ok_or(ErrorCode::ArithmeticOverflow)?
        .checked_mul(105)
        .ok_or(ErrorCode::ArithmeticOverflow)? // +5%
        .checked_div(100)
        .ok_or(ErrorCode::ArithmeticOverflow)?
        .try_into()
        .map_err(|_| ErrorCode::ArithmeticOverflow.into())
}
