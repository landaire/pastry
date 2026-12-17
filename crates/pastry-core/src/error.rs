#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseIdError {
    #[error("public paste number must be a positive decimal integer without leading zeros")]
    PublicNumber,

    #[error("private paste ID has {length} characters, expected {expected}")]
    PrivateLength { length: usize, expected: usize },

    #[error("private paste ID contains {character:?}, which is not a lowercase base32 digit")]
    PrivateCharacter { character: char },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("visibility {text:?} is neither \"public\" nor \"private\"")]
pub struct ParseVisibilityError {
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("link preview {text:?} is neither \"shown\" nor \"hidden\"")]
pub struct ParseLinkPreviewError {
    pub text: String,
}
