use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::DishResolver;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(untagged)]
pub enum IngredientIcon {
    Single(String),
    Multiple(Vec<String>),
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RequiredIngredient {
    pub id: String,
    pub name: String,
    pub icon: IngredientIcon,
    pub style: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct FixedRecipe {
    pub id: String,
    pub name: String,
    pub category: String,
    pub difficulty: String,
    pub cookware: String,
    pub stamina: i32,
    pub effect: String,
    pub recipe_type: String,
    pub recipe_source: String,
    pub required_ingredients: Vec<RequiredIngredient>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RecipeDataset {
    pub id: String,
    pub page_updated: String,
    pub fixed_recipe_count: usize,
    pub fixed_recipes: Vec<FixedRecipe>,
}

impl RecipeDataset {
    pub fn from_json(text: &str) -> Result<Self, String> {
        let dataset: Self = serde_json::from_str(text).map_err(|error| error.to_string())?;
        dataset.validate()?;
        Ok(dataset)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() || self.page_updated.trim().is_empty() {
            return Err("Dataset id and page_updated must not be blank".to_owned());
        }
        if self.fixed_recipe_count != self.fixed_recipes.len() {
            return Err(format!(
                "fixed_recipe_count is {}, but fixed_recipes contains {} entries",
                self.fixed_recipe_count,
                self.fixed_recipes.len()
            ));
        }
        if self.fixed_recipes.is_empty() {
            return Err("Dataset must contain at least one fixed recipe".to_owned());
        }

        let mut ids = HashSet::new();
        for recipe in &self.fixed_recipes {
            if recipe.id.trim().is_empty() || !ids.insert(&recipe.id) {
                return Err("Recipe IDs must be non-blank and unique".to_owned());
            }
            if recipe.name.trim().is_empty()
                || recipe.category.trim().is_empty()
                || recipe.difficulty.trim().is_empty()
                || recipe.cookware.trim().is_empty()
                || recipe.recipe_type.trim().is_empty()
                || recipe.recipe_source.trim().is_empty()
            {
                return Err("Required recipe text fields must not be blank".to_owned());
            }
            if recipe.stamina < 0 {
                return Err("Recipe stamina must not be negative".to_owned());
            }
            for ingredient in &recipe.required_ingredients {
                if ingredient.id.trim().is_empty() || !ids.insert(&ingredient.id) {
                    return Err("Recipe and ingredient IDs must be non-blank and unique".to_owned());
                }
                if ingredient.name.trim().is_empty() {
                    return Err("Ingredient names must not be blank".to_owned());
                }
                if !matches!(ingredient.style.as_str(), "" | "紫色" | "金色") {
                    return Err("Ingredient styles must be empty, 紫色, or 金色".to_owned());
                }
            }
        }
        Ok(())
    }

    /// OCR candidates come from recipe names, preserving first-seen spelling.
    pub fn ocr_names(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        self.fixed_recipes
            .iter()
            .filter_map(|recipe| {
                let key = DishResolver::normalize(&recipe.name);
                if key.is_empty() || !seen.insert(key) {
                    None
                } else {
                    Some(recipe.name.clone())
                }
            })
            .collect()
    }

    pub fn filter(&self, filters: &RecipeFilters) -> Vec<FixedRecipe> {
        let query = filters.query.trim().to_lowercase();
        self.fixed_recipes
            .iter()
            .filter(|recipe| {
                (query.is_empty() || searchable_text(recipe).to_lowercase().contains(&query))
                    && (filters.difficulties.is_empty()
                        || filters.difficulties.contains(&recipe.difficulty))
                    && (filters.cookwares.is_empty()
                        || filters.cookwares.contains(&recipe.cookware))
                    && (filters.effects.is_empty()
                        || (!recipe.effect.is_empty() && filters.effects.contains(&recipe.effect)))
                    && (filters.stamina_recoveries.is_empty()
                        || filters.stamina_recoveries.contains(&recipe.stamina))
            })
            .cloned()
            .collect()
    }

    pub fn difficulties(&self) -> Vec<String> {
        sorted_strings(
            self.fixed_recipes
                .iter()
                .map(|recipe| recipe.difficulty.clone()),
        )
    }

    pub fn cookwares(&self) -> Vec<String> {
        sorted_strings(
            self.fixed_recipes
                .iter()
                .map(|recipe| recipe.cookware.clone()),
        )
    }

    pub fn effects(&self) -> Vec<String> {
        sorted_strings(
            self.fixed_recipes
                .iter()
                .filter(|recipe| !recipe.effect.is_empty())
                .map(|recipe| recipe.effect.clone()),
        )
    }

    pub fn stamina_recoveries(&self) -> Vec<i32> {
        let mut values: Vec<_> = self
            .fixed_recipes
            .iter()
            .map(|recipe| recipe.stamina)
            .collect();
        values.sort_unstable();
        values.dedup();
        values
    }

    pub fn lookup(&self, dish_name: &str) -> Vec<FixedRecipe> {
        let key = DishResolver::normalize(dish_name);
        if key.is_empty() {
            return Vec::new();
        }
        self.fixed_recipes
            .iter()
            .filter(|recipe| DishResolver::normalize(&recipe.name) == key)
            .cloned()
            .collect()
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RecipeFilters {
    pub query: String,
    pub difficulties: HashSet<String>,
    pub cookwares: HashSet<String>,
    pub effects: HashSet<String>,
    pub stamina_recoveries: HashSet<i32>,
}

pub trait RecipeProvider {
    fn lookup(&self, dish_name: &str) -> Vec<FixedRecipe>;
}

#[derive(Clone, Debug)]
pub struct CatalogRecipeProvider(pub RecipeDataset);

impl RecipeProvider for CatalogRecipeProvider {
    fn lookup(&self, dish_name: &str) -> Vec<FixedRecipe> {
        self.0.lookup(dish_name)
    }
}

fn searchable_text(recipe: &FixedRecipe) -> String {
    [
        recipe.name.clone(),
        recipe.category.clone(),
        recipe
            .required_ingredients
            .iter()
            .map(|ingredient| ingredient.name.as_str())
            .collect::<Vec<_>>()
            .join(" "),
        recipe.effect.clone(),
        recipe.cookware.clone(),
        recipe.difficulty.clone(),
        recipe.stamina.to_string(),
    ]
    .join(" ")
}

fn sorted_strings(values: impl Iterator<Item = String>) -> Vec<String> {
    let mut values: Vec<_> = values.collect();
    values.sort();
    values.dedup();
    values
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_dataset_matches_source_shape_and_retains_icon_values() {
        let dataset =
            RecipeDataset::from_json(include_str!("../../../assets/recipes.json")).unwrap();
        assert_eq!(dataset.fixed_recipe_count, 153);
        assert_eq!(dataset.fixed_recipes.len(), 153);
        assert!(dataset
            .fixed_recipes
            .iter()
            .any(|recipe| recipe.effect.is_empty()));
        assert!(dataset
            .fixed_recipes
            .iter()
            .flat_map(|recipe| &recipe.required_ingredients)
            .any(|ingredient| ingredient.name == "水果/鲜花"));
        assert!(dataset
            .fixed_recipes
            .iter()
            .flat_map(|recipe| &recipe.required_ingredients)
            .any(|ingredient| matches!(&ingredient.icon, IngredientIcon::Single(_))));
        assert!(dataset
            .fixed_recipes
            .iter()
            .flat_map(|recipe| &recipe.required_ingredients)
            .any(|ingredient| matches!(&ingredient.icon, IngredientIcon::Multiple(_))));
        assert_eq!(dataset.ocr_names().len(), 153);
        assert_eq!(dataset.lookup(&dataset.fixed_recipes[0].name).len(), 1);
    }

    #[test]
    fn ingredient_color_names_are_split_into_style() {
        let dataset =
            RecipeDataset::from_json(include_str!("../../../assets/recipes.json")).unwrap();
        let ingredients: Vec<_> = dataset
            .fixed_recipes
            .iter()
            .flat_map(|recipe| &recipe.required_ingredients)
            .collect();
        let purple = ingredients
            .iter()
            .filter(|ingredient| ingredient.style == "紫色")
            .count();
        let gold = ingredients
            .iter()
            .filter(|ingredient| ingredient.style == "金色")
            .count();

        assert_eq!(purple, 66);
        assert_eq!(gold, 30);
        assert!(ingredients.iter().all(|ingredient| {
            !ingredient.name.contains("紫色") && !ingredient.name.contains("金色")
        }));
        assert!(ingredients.iter().any(|ingredient| {
            ingredient.name == "素菜/荤菜" && ingredient.style == "金色"
        }));
        assert!(ingredients.iter().any(|ingredient| {
            ingredient.name == "水果"
                && ingredient.style == "紫色"
                && ingredient.icon == IngredientIcon::Single("fruits.png".to_owned())
        }));
        assert!(ingredients
            .iter()
            .any(|ingredient| ingredient.style.is_empty()));
    }

    #[test]
    fn every_ingredient_has_an_explicit_style_string_in_source_json() {
        let dataset: serde_json::Value =
            serde_json::from_str(include_str!("../../../assets/recipes.json")).unwrap();
        let ingredients = dataset["fixed_recipes"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|recipe| recipe["required_ingredients"].as_array().unwrap());

        assert!(ingredients
            .into_iter()
            .all(|ingredient| ingredient["style"].is_string()));
    }

    #[test]
    fn ingredient_quantity_text_is_preserved_with_empty_style() {
        let ingredient: RequiredIngredient = serde_json::from_str(
            r#"{"id":"ingredient-1","name":"水果×1","icon":"FoodTypeIcon_003.png","style":""}"#,
        )
        .unwrap();

        assert_eq!(ingredient.name, "水果×1");
        assert_eq!(ingredient.style, "");
    }

    #[test]
    fn filter_combines_dimensions_and_keeps_source_order() {
        let dataset =
            RecipeDataset::from_json(include_str!("../../../assets/recipes.json")).unwrap();
        let mut filters = RecipeFilters {
            query: "  四时蔬果汤 ".to_owned(),
            ..Default::default()
        };
        filters.difficulties.insert("简单".to_owned());
        filters.cookwares.insert("煮锅".to_owned());
        filters.effects.insert("快速翻土 一阶 × 40秒".to_owned());
        filters.stamina_recoveries.insert(50);
        let results = dataset.filter(&filters);
        assert_eq!(
            results
                .iter()
                .map(|recipe| recipe.id.as_str())
                .collect::<Vec<_>>(),
            ["recipe-004"]
        );
    }

    #[test]
    fn lookup_and_ocr_deduplicate_names_but_lookup_returns_all_records() {
        let mut dataset =
            RecipeDataset::from_json(include_str!("../../../assets/recipes.json")).unwrap();
        let mut duplicate = dataset.fixed_recipes[0].clone();
        duplicate.id = "duplicate-recipe".to_owned();
        duplicate.required_ingredients.clear();
        dataset.fixed_recipe_count += 1;
        dataset.fixed_recipes.push(duplicate);

        assert_eq!(dataset.ocr_names().len(), 153);
        assert_eq!(dataset.lookup(&dataset.fixed_recipes[0].name).len(), 2);
    }

    #[test]
    fn validation_rejects_count_mismatch_and_duplicate_ids() {
        let mut dataset =
            RecipeDataset::from_json(include_str!("../../../assets/recipes.json")).unwrap();
        dataset.fixed_recipe_count -= 1;
        assert!(dataset
            .validate()
            .unwrap_err()
            .contains("fixed_recipe_count"));

        dataset.fixed_recipe_count += 1;
        dataset.fixed_recipes[1].id = dataset.fixed_recipes[0].id.clone();
        assert!(dataset.validate().unwrap_err().contains("IDs"));
    }

    #[test]
    fn old_schema_is_not_accepted_as_a_compatibility_format() {
        assert!(RecipeDataset::from_json(
            r#"{"schemaVersion":1,"dataVersion":"old","recipes":[]}"#
        )
        .is_err());
    }
}
