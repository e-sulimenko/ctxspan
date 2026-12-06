const {queryMixin} = require('../../helpers/crudSchemaMixins');
const {PanelType} = require('../types/PanelType');

// Only the names the mixin really creates survive the intersection.
module.exports = {
  ...queryMixin({
    type: PanelType,
    pickedQueries: ['get', 'getDistinctByRegex', 'getPanelSize'],
  }),
};
