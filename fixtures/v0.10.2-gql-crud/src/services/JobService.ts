import CrudService from './crud/CrudService';

export class JobService extends CrudService {
  constructor(contextQuery = {}) {
    super('Job', contextQuery);
  }

  public async list(params: any) {
    return super.list(params);
  }
}

export default JobService;
