use proc_macro::TokenStream;
use quote::{format_ident, quote};
use syn::{
    Ident, Result, Token, Type, TypePath,
    parse::{Parse, ParseStream},
    parse_macro_input,
};

#[derive(Debug)]
struct HeaderConfig {
    target: TypePath,
    fields: Vec<HeaderField>,
}

#[derive(Debug)]
struct HeaderField {
    name: Ident,
    ty: Type,
}

impl Parse for HeaderConfig {
    fn parse(input: ParseStream) -> Result<Self> {
        let target: TypePath = input.parse()?;
        let content;
        syn::braced!(content in input);

        let mut fields = Vec::new();
        while !content.is_empty() {
            let name: Ident = content.parse()?;
            content.parse::<Token![:]>()?;
            let ty: Type = content.parse()?;
            fields.push(HeaderField { name, ty });
            if content.peek(Token![,]) {
                content.parse::<Token![,]>()?;
            }
        }
        Ok(HeaderConfig { target, fields })
    }
}

#[proc_macro]
pub fn gen_packet_from(input: TokenStream) -> TokenStream {
    let config: HeaderConfig = parse_macro_input!(input as HeaderConfig);
    let target = &config.target;

    let mut offset_expr = quote!(0usize);
    let mut getters = Vec::new();
    let mut setters = Vec::new();
    let mut offset_constants = Vec::new();

    for field in &config.fields {
        let name = &field.name;
        let ty = &field.ty;

        // ===== compile-time bit offset of this field =====
        let current_offset = offset_expr.clone();
        offset_expr = quote! { #offset_expr + <#ty>::BITS };

        let offset_const_name = format_ident!("{}_OFFSET", name.to_string().to_uppercase());
        offset_constants.push(quote! {
            pub const #offset_const_name: usize = #current_offset;
        });

        let getter_name = name.clone();
        let setter_name = format_ident!("set_{}", name.clone());

        // skip private “_pad” style fields
        if name.to_string().starts_with('_') {
            continue;
        }

        getters.push(quote! {
            #[inline]
            pub fn #getter_name(&self) -> Result<#ty, PacketError> {
                debug_assert!(self.bytes.len() >= Self::PACKET_HEADER_BYTES);
                let header_bytes: &[u8; Self::PACKET_HEADER_BYTES] = self.bytes
                    .get(..Self::PACKET_HEADER_BYTES)
                    .ok_or(PacketError::TruncatedHeader)?
                    .try_into()
                    .map_err(|_| PacketError::TruncatedHeader)?;

                const FIELD_START_BIT: usize = #current_offset;
                const FIELD_BITS: usize = <#ty>::BITS;
                const FIELD_BYTES: usize = <#ty>::BYTES;

                debug_assert_ne!(FIELD_BITS, 0, "0-bit fields make no semantic sense and are thus not allowed.");

                const FIELD_BIT_OFFSET: usize = FIELD_START_BIT % 8;
                const FIELD_START_BYTE: usize = FIELD_START_BIT / 8;
                const OFFSET_FIELD_BYTES: usize = (FIELD_BIT_OFFSET + FIELD_BITS).div_ceil(8);

                // 1. create mask (BE).
                const MASK: [u8; OFFSET_FIELD_BYTES] = {
                    let mut m = [u8::MAX; OFFSET_FIELD_BYTES];
                    let end_bit = FIELD_BIT_OFFSET + FIELD_BITS;
                    m[0] <<= FIELD_BIT_OFFSET;
                    if OFFSET_FIELD_BYTES > 0 {
                        m[OFFSET_FIELD_BYTES - 1] &= u8::MAX
                            >> ((8 - (end_bit % 8)) % 8);
                    }
                    m
                };

                // 2. extract masked source bytes.
                let mut extracted: [u8; OFFSET_FIELD_BYTES] = [0; OFFSET_FIELD_BYTES];
                for i in 0..OFFSET_FIELD_BYTES {
                    extracted[i] = header_bytes[FIELD_START_BYTE + i] & MASK[i];
                }

                // 3. inverse offset shift.
                let mut out: [u8; FIELD_BYTES] = [0; FIELD_BYTES];
                for i in 0..FIELD_BYTES {
                    out[i] |= extracted[i] >> FIELD_BIT_OFFSET;
                    if FIELD_BIT_OFFSET > 0 && i + 1 < OFFSET_FIELD_BYTES {
                        let spill = extracted[i + 1] << (8 - FIELD_BIT_OFFSET);
                        out[i] |= spill;
                    }
                }

                // 4. convert into the type.
                Ok(<#ty>::from_be_bytes(out))
            }
        });

        setters.push(quote! {
            #[inline]
            pub fn #setter_name(&mut self, value: #ty) -> Result<(), PacketError> {
                debug_assert!(self.bytes.len() >= Self::PACKET_HEADER_BYTES);
                let header_bytes: &mut [u8; Self::PACKET_HEADER_BYTES] = self.bytes
                    .get_mut(..Self::PACKET_HEADER_BYTES)
                    .ok_or(PacketError::TruncatedHeader)?
                    .try_into()
                    .map_err(|_| PacketError::TruncatedHeader)?;

                const FIELD_START_BIT: usize = #current_offset;
                const FIELD_BITS: usize = <#ty>::BITS;
                const FIELD_BYTES: usize = <#ty>::BYTES;

                debug_assert_ne!(FIELD_BITS, 0, "0-bit fields make no semantic sense and are thus not allowed.");


                const FIELD_BIT_OFFSET: usize = FIELD_START_BIT % 8;
                const FIELD_START_BYTE: usize = FIELD_START_BIT / 8;
                const OFFSET_FIELD_BYTES: usize = (FIELD_BIT_OFFSET + FIELD_BITS).div_ceil(8);

                let field_bytes = <#ty>::to_be_bytes(&value);

                // 1. apply offset shift.
                let mut shifted: [u8; OFFSET_FIELD_BYTES] = [0; OFFSET_FIELD_BYTES];
                for i in 0..FIELD_BYTES {
                    let main = field_bytes[i] << FIELD_BIT_OFFSET;
                    shifted[i] |= main;
                    if FIELD_BIT_OFFSET > 0 && i + 1 < OFFSET_FIELD_BYTES {
                        let spill = field_bytes[i] >> (8 - FIELD_BIT_OFFSET);
                        shifted[i + 1] |= spill;
                    }
                }

                // 2. create mask (BE).
                const MASK: [u8; OFFSET_FIELD_BYTES] = {
                    let mut m = [u8::MAX; OFFSET_FIELD_BYTES];
                    let end_bit = FIELD_BIT_OFFSET + FIELD_BITS;
                    m[0] <<= FIELD_BIT_OFFSET;
                    if OFFSET_FIELD_BYTES > 0 {
                        m[OFFSET_FIELD_BYTES - 1] &= u8::MAX
                            >> ((8 - (end_bit % 8)) % 8);
                    }
                    m
                };

                // 3. write into header_bytes
                for i in 0..OFFSET_FIELD_BYTES {
                    header_bytes[FIELD_START_BYTE + i] =
                        (header_bytes[FIELD_START_BYTE + i] & !MASK[i]) | (shifted[i] & MASK[i]);
                }
                Ok(())
            }
        });
    }

    // total header length
    let total_bits = offset_expr;

    // generate `impl Packet`
    let expanded = quote! {
        #[derive(Debug, Clone)]
        pub enum PacketError {
            TruncatedHeader,
        }

        impl std::fmt::Display for PacketError {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                match self {
                    Self::TruncatedHeader => write!(f, "Packet buffer too small"),
                }
            }
        }

        impl std::error::Error for PacketError {}


        impl #target {
            pub const PACKET_HEADER_BITS  : usize = #total_bits;
            pub const PACKET_HEADER_BYTES : usize = Self::PACKET_HEADER_BITS.div_ceil(8);

            #(#offset_constants)*

            #(#getters)*
            #(#setters)*
        }
    };

    expanded.into()
}
