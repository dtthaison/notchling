### The Inbox card that asks you to allow bots for a project. The maintainer reviews every change to this file, in every language.

## What the request does

# What a bot request does: set up the bots of a template. $template is the template's name; $count is how many bots it sets up.
consent-bots-install = { $count ->
    [one] Sets up { $count } bot from the { $template } template
   *[other] Sets up { $count } bots from the { $template } template
}
